import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";
import { earlierRuns, fingerprints, INSTALL, JOBS, jobsIn, MAX_AGE_MS, QUERY, record, reuse } from "./linux-reuse.mjs";

const YAML = requirePackage("yaml");
const REPO = fileURLToPath(new URL("../../", import.meta.url));
const { jobs, name: WORKFLOW } = YAML.parse(readFileSync(join(REPO, ".github/workflows/linux.yml"), "utf8"));
const require = createRequire(import.meta.url);
const gate = require("../../.github/land/gate.cjs");
const vouch = require("../../.github/vouch/vouch.cjs");
const NOW = Date.parse("2026-12-27T12:00:00Z");
const SHA = "a".repeat(40);
const PR_SUITES = ["deb", "flatpak-ubuntu"];
const ALL_SUITES = ["deb", "rpm-fedora", "rpm-alma", "rpm-opensuse", "flatpak-ubuntu", "flatpak-fedora"];
const NEW_SUITES = ALL_SUITES.filter((suite) => !PR_SUITES.includes(suite));
const installs = (suites) => suites.map((suite) => `x64_install_${suite}`);
const PACKAGING = { full: "true", package_build: "true", arm64_build: "false", install_suites: JSON.stringify(PR_SUITES), main_thread_waits: "false", version: "0.3.0" };
const FAST = { ...PACKAGING, full: "false" };
const NOTHING = { ...FAST, package_build: "false" };
const FULL_CI = { ...PACKAGING, arm64_build: "true", install_suites: JSON.stringify(ALL_SUITES) };
const recording = (scope) => ({ ...scope, main_thread_waits: "true" });
const SCOPES = [PACKAGING, FAST, NOTHING, FULL_CI].flatMap((scope) => [scope, recording(scope)]);
const ARM64 = ["arm64_build", "arm64_verify"];

const compiled = new Map();
function evaluate(expression, context) {
  const names = Object.keys(context);
  const key = `${names} ${expression}`;
  if (!compiled.has(key)) {
    const source = String(expression).replace(/^\$\{\{|\}\}$/g, "").replace(/\bneeds\.([\w-]+)/g, 'needs["$1"]');
    compiled.set(key, new Function(...names, `return ${source}`));
  }
  return compiled.get(key)(...Object.values(context));
}

function started(outputs, scope) {
  const context = {
    cancelled: () => false, inputs: { version: "", build: "", cpu: "" },
    needs: { gate: { result: "skipped", outputs: {} }, identity: { result: "success", outputs: { ...scope, ...outputs } } },
  };
  const single = Object.keys(JOBS).filter((job) => evaluate(jobs[JOBS[job].id].if, context));
  return evaluate(jobs[INSTALL.id].if, context) ? [...single, ...installs(JSON.parse(context.needs.identity.outputs.install_suites))] : single;
}

const noted = (scope) => {
  const [, title, message] = record(scope).match(/^::notice title=([^:]+)::(.*)$/);
  return [{ title, message }];
};
const suite = (id, scope, results = {}, { draft = false, notes = noted(scope), age = 60_000, workflow = "Linux", file = { path: ".github/workflows/linux.yml" }, event = "pull_request", total } = {}) => {
  const planned = started({}, scope);
  const nodes = [{ name: `identity${draft ? " (draft)" : ""}`, conclusion: "SUCCESS" }];
  const known = jobsIn({ ...recording(scope), full: "true" });
  for (const [job, { checks, unsplit }] of Object.entries(known)) {
    const conclusion = job in results ? results[job] : planned.includes(job) ? "SUCCESS" : "SKIPPED";
    if (conclusion !== "SKIPPED") nodes.push(...checks.map((name) => ({ name, conclusion: name in results ? results[name] : conclusion })));
    else if (!nodes.some((check) => check.name === (unsplit ?? checks[0]))) nodes.push({ name: unsplit ?? checks[0], conclusion });
  }
  for (const [job, { name }] of Object.entries(jobs)) {
    if (job === "gate" || job.startsWith("release-")) nodes.push({ name: name ?? job, conclusion: "SKIPPED" });
  }
  return {
    createdAt: new Date(NOW - age).toISOString(),
    workflowRun: { databaseId: id, event, file, workflow: { name: workflow } },
    checkRuns: { totalCount: total ?? nodes.length, nodes },
    ready: { nodes: draft ? [] : [{ annotations: { nodes: notes } }] },
    draft: { nodes: draft ? [{ annotations: { nodes: notes } }] : [] },
  };
};
const repositoryOf = (suites, { base = "main", changes = [], pulls = [{ number: 7, headRefOid: SHA }], head = SHA, totalSuites } = {}) => ({
  pullRequest: { headRefOid: head, baseRefName: base, timelineItems: { nodes: changes.map((createdAt) => ({ createdAt })) } },
  object: { associatedPullRequests: { totalCount: pulls.length, nodes: pulls }, checkSuites: { totalCount: totalSuites ?? suites.length, nodes: suites } },
});
const runsOf = (suites, options) => earlierRuns({ repository: repositoryOf(suites, options), sha: SHA, number: 7, defaultBranch: "main", runId: 99, now: NOW });
const runsAfter = (suites, scope) => started(reuse({ runs: runsOf(suites), scope }), scope);
const allSkipped = Object.fromEntries(Object.keys(jobsIn(recording(FULL_CI))).map((job) => [job, "SKIPPED"]));

test("full-ci on a commit where every planned job passed starts no job", () => {
  for (const scope of [FULL_CI, recording(FULL_CI), PACKAGING, FAST]) {
    assert.ok(started({}, scope).length > 0, "without a lookup every planned job runs");
    assert.deepEqual(runsAfter([suite(10, scope)], scope), []);
  }
});

test("full-ci runs only arm64 when every x64 job it asks for passed", () => {
  assert.deepEqual(runsAfter([suite(10, FULL_CI, { arm64_build: "CANCELLED", arm64_verify: "CANCELLED" })], FULL_CI), ARM64);
  const [installed, armLess] = [suite(10, PACKAGING), suite(20, FULL_CI, { ...allSkipped, x64_build: "SUCCESS", ...Object.fromEntries(installs(NEW_SUITES).map((job) => [job, "SUCCESS"])) })];
  assert.deepEqual(runsAfter([installed, armLess], FULL_CI), ARM64, "installs that passed in two runs add up");
});

test("full-ci after a green packaging run adds arm64 and the other distros, and builds x64 again for them", () => {
  const outputs = reuse({ runs: runsOf([suite(10, PACKAGING)]), scope: FULL_CI });
  assert.deepEqual(outputs, { reuse_scripts: "true", reuse_x64_verify: "true", install_suites: JSON.stringify(NEW_SUITES) });
  assert.deepEqual(started(outputs, FULL_CI), ["x64_build", ...ARM64, ...installs(NEW_SUITES)]);
});

test("a build that can't be installed on other distros never stands in for one that can", () => {
  const everythingButScripts = started({}, FULL_CI).filter((job) => job !== "scripts");
  assert.deepEqual(runsAfter([suite(10, FAST)], FULL_CI), everythingButScripts);
  assert.deepEqual(runsAfter([suite(10, NOTHING)], FULL_CI), started({}, FULL_CI));
  assert.deepEqual(runsAfter([suite(10, NOTHING, {}, { draft: true })], FULL_CI), started({}, FULL_CI));
  assert.deepEqual(runsAfter([suite(10, FULL_CI)], { ...FULL_CI, version: "0.3.1" }), everythingButScripts);
});

test("a job that didn't pass runs again with its build, and its passed siblings don't", () => {
  const scope = recording(FULL_CI);
  const known = jobsIn(scope);
  for (const conclusion of ["FAILURE", "CANCELLED", "TIMED_OUT", "SKIPPED", "NEUTRAL", "STARTUP_FAILURE", null]) {
    for (const [job, { build, checks }] of Object.entries(known)) {
      const expected = Object.keys(known).filter((other) => other === job || other === build || known[other].build === job);
      assert.deepEqual(runsAfter([suite(10, scope, { [job]: conclusion })], scope), expected, `${job} ${conclusion}`);
      if (checks.length > 1) assert.deepEqual(runsAfter([suite(10, scope, { [checks[1]]: conclusion })], scope), expected, `${checks[1]} ${conclusion}`);
    }
  }
});

test("the newest run that didn't skip a job decides", () => {
  assert.deepEqual(runsAfter([suite(10, FULL_CI), suite(20, FULL_CI, allSkipped)], FULL_CI), [], "a run that reused everything stays reusable");
  assert.deepEqual(runsAfter([suite(10, FULL_CI), suite(20, FULL_CI, { ...allSkipped, x64_build: "SUCCESS", x64_verify: "FAILURE" })], FULL_CI), ["x64_build", "x64_verify"]);
  assert.deepEqual(runsAfter([suite(10, FULL_CI, { x64_verify: "FAILURE" }), suite(20, FULL_CI, { ...allSkipped, x64_build: "SUCCESS", x64_verify: "SUCCESS" })], FULL_CI), []);
  for (const [unsplit, expected] of [[INSTALL.unsplit, ["x64_build", ...installs(ALL_SUITES)]], [JOBS.x64_verify.unsplit, ["x64_build", "x64_verify"]]]) {
    const newer = suite(20, FULL_CI, allSkipped);
    newer.checkRuns.nodes.find((check) => check.name === unsplit).conclusion = "CANCELLED";
    assert.deepEqual(runsAfter([suite(10, FULL_CI), newer], FULL_CI), expected, `${unsplit} was cancelled before it split`);
  }
});

test("no mix of earlier results or scopes lets a job wait for a build that doesn't run, or reuses a job that never passed", () => {
  const x64 = ["x64_build", "x64_verify", ...installs(PR_SUITES)];
  const mixes = x64.reduce((all, job) => all.flatMap((mix) => ["SUCCESS", "FAILURE", "SKIPPED"].map((result) => ({ ...mix, [job]: result }))), [{}]);
  let reusedSomething = 0;
  const judge = (older, newer, scope) => {
    const known = jobsIn(scope);
    const ran = started(reuse({ runs: runsOf([older, newer]), scope }), scope);
    const passedIn = (run, job) => known[job].checks.every((name) => run.checkRuns.nodes.some((check) => check.name === name && check.conclusion === "SUCCESS"));
    for (const job of started({}, scope)) {
      const { build } = known[job];
      if (ran.includes(job)) assert.ok(!build || ran.includes(build), `${job} waits for ${build}, which was skipped`);
      else {
        reusedSomething += 1;
        assert.ok([older, newer].some((run) => passedIn(run, job) && (!build || passedIn(run, build))), `${job} never passed with its build`);
      }
    }
  };
  for (const older of mixes.map((mix) => suite(10, PACKAGING, mix))) {
    for (const newer of mixes.map((mix) => suite(20, PACKAGING, mix))) judge(older, newer, PACKAGING);
  }
  for (const older of SCOPES) for (const newer of SCOPES) for (const scope of SCOPES) judge(suite(10, older), suite(20, newer), scope);
  assert.ok(reusedSomething > 100);
});

test("unclear scope answers reuse nothing they could change", () => {
  const { install_suites, ...values } = recording(FULL_CI);
  for (const name of Object.keys(values)) {
    for (const value of ["", undefined]) {
      const scope = { ...recording(FULL_CI), [name]: value };
      const outputs = reuse({ runs: runsOf([suite(10, recording(FULL_CI), {}, { notes: noted(scope) })]), scope });
      for (const [job, { reads }] of Object.entries(JOBS).filter(([, { reads }]) => reads.includes(name))) {
        assert.equal(fingerprints(scope)[job], undefined, `${job} reads ${reads}`);
        assert.equal(outputs[`reuse_${job}`], undefined, `${job} ${name}=${value}`);
      }
    }
  }
  for (const suites of ["", undefined, "[", "{}"]) assert.throws(() => reuse({ runs: [], scope: { ...FULL_CI, install_suites: suites } }), `install_suites=${suites}`);
});

test("a run whose scope can't be read is never reused", () => {
  const [note] = noted(FULL_CI);
  for (const [why, notes] of [
    ["no notice", []], ["two records", [note, note]], ["an empty record", [{ ...note, message: "" }]],
    ["a cut-off record", [{ ...note, message: note.message.slice(0, 12) }]], ["another title", [{ ...note, title: "Windows job scopes" }]],
  ]) assert.deepEqual(runsAfter([suite(10, FULL_CI, {}, { notes })], FULL_CI), started({}, FULL_CI), why);
  assert.ok(record(recording(FULL_CI)).length < 4096, "the runner cuts longer notices");
});

test("a run counts only for this pull request's commit, base and last day", () => {
  assert.equal(runsOf([suite(10, FULL_CI)]).length, 1);
  for (const [why, suites, options] of [
    ["another workflow", [suite(10, FULL_CI, {}, { workflow: "Windows" })]],
    ["a manual run", [suite(10, FULL_CI, {}, { event: "workflow_dispatch" })]],
    ["this run", [suite(99, FULL_CI)]],
    ["over a day old", [suite(10, FULL_CI, {}, { age: MAX_AGE_MS + 1 })]],
    ["a stacked base", [suite(10, FULL_CI)], { base: "stack/a" }],
    ["a base changed since", [suite(10, FULL_CI)], { changes: [new Date(NOW - 30_000).toISOString()] }],
    ["a newer head", [suite(10, FULL_CI)], { head: "b".repeat(40) }],
    ["a second pull request on the commit", [suite(10, FULL_CI)], { pulls: [{ number: 7, headRefOid: SHA }, { number: 8, headRefOid: SHA }] }],
    ["suites that weren't all read", [suite(10, FULL_CI)], { totalSuites: 101 }],
    ["checks that weren't all read", [suite(10, FULL_CI, {}, { total: 41 })]],
  ]) assert.deepEqual(runsOf(suites, options), [], why);
  assert.ok(suite(10, recording(FULL_CI)).checkRuns.totalCount <= Number(QUERY.match(/checkRuns\(first: (\d+), filterBy: \{ checkType: LATEST \}\)/)[1]), "the lookup reads every check of the largest run");
});

test("a run named Linux from another workflow file, or from an unknown one, reuses nothing", () => {
  for (const file of [{ path: ".github/workflows/kani.yml" }, { path: "" }, {}, null]) {
    const posing = suite(20, FULL_CI, {}, { file });
    assert.deepEqual(runsOf([posing]), [], JSON.stringify(file));
    assert.deepEqual(runsOf([suite(10, FULL_CI), posing]), [], `${JSON.stringify(file)} after a real run`);
  }
  const other = suite(20, FULL_CI, {}, { workflow: "Kani", file: { path: ".github/workflows/kani.yml" } });
  assert.deepEqual(runsOf([suite(10, FULL_CI), other]).map((run) => run.id), [10], "a workflow with its own name changes nothing");
});

test("the lookup runs only for a label's first attempt, and every pull request run records its scopes", () => {
  const { steps, permissions, name } = jobs.identity;
  const step = steps.find((item) => item.id === "reuse");
  const runs = (event_name, action, run_attempt = 1) => evaluate(step.if, { github: { event_name, run_attempt, event: { action } } });
  assert.equal(runs("pull_request", "labeled"), true);
  assert.equal(runs("pull_request", "labeled", 2), false, "Re-run all jobs runs everything");
  for (const action of ["opened", "synchronize", "reopened", "ready_for_review"]) assert.equal(runs("pull_request", action), false, action);
  for (const event of ["push", "workflow_dispatch", "workflow_call"]) assert.equal(runs(event), false, event);
  const recorder = steps.find((item) => item.run === "node default-branch/scripts/ci/linux-reuse.mjs --record");
  assert.equal(recorder.if, "github.event_name == 'pull_request'");
  for (const item of [step, recorder]) {
    assert.equal(item["continue-on-error"], true);
    assert.equal(item.env.SCOPE, "${{ toJSON(steps.depth.outputs) }}");
    assert.equal(item.env.VERSION, "${{ steps.identity.outputs.version }}");
    assert.ok(steps.indexOf(item) > steps.findIndex((other) => other.id === "depth"));
  }
  assert.match(QUERY, new RegExp(`checkName: "${name.split("$")[0]}"`));
  assert.equal(permissions.checks, "read");
  assert.equal(step.run, "node default-branch/scripts/ci/linux-reuse.mjs");
  const checkouts = steps.filter((item) => item.uses?.startsWith("actions/checkout@"));
  const [own, pinned] = checkouts;
  assert.equal(checkouts.length, 2);
  assert.deepEqual([own.with.ref, own.with.path, own.if], [undefined, undefined, undefined], "planning reads this run's own commit");
  assert.doesNotMatch(own.with["sparse-checkout"], /reuse/);
  assert.deepEqual([pinned.with.ref, pinned.with.path, pinned.if], ["${{ github.event.repository.default_branch }}", "default-branch", "github.event_name == 'pull_request'"]);
  assert.deepEqual(pinned.with["sparse-checkout"].trim().split("\n"), ["/scripts/ci/check-reuse.mjs", "/scripts/ci/linux-reuse.mjs"]);
  assert.equal(pinned["continue-on-error"], true, "a failed checkout costs the lookup, not the run");
  assert.ok(steps.indexOf(pinned) > steps.findIndex((item) => item.id === "depth") && steps.indexOf(pinned) < steps.indexOf(recorder));
});

test("every identity output a job reads decides whether it can be reused, except the ones that can't change its verdict", () => {
  const UNRECORDED = ["build", "started", "engine_history"];
  const known = { ...JOBS, x64_install: { ...INSTALL, checks: ALL_SUITES.map((name) => INSTALL.unsplit.replace("${{ matrix.suite }}", name)) } };
  assert.deepEqual(Object.values(known).map(({ id }) => id).sort(), Object.keys(jobs).filter((id) => id.startsWith("gpui-")).sort(), "every job a pull request can start");
  const waiting = Object.keys(jobs).filter((id) => id.startsWith("gpui-") && jobs[id].steps.some((step) => step.env?.BINS));
  assert.deepEqual(Object.values(known).filter(({ build }) => build).map(({ id }) => id).sort(), waiting.sort(), "each job that waits for binaries names its build");
  for (const [job, { id, checks, unsplit, reads, build }] of Object.entries(known)) {
    const definition = jobs[id];
    const read = new Set([...JSON.stringify(definition).matchAll(/needs\.identity\.outputs\.(\w+)/g)].map(([, name]) => name));
    assert.ok(read.delete(`reuse_${job}`), `${job} skips when it can be reused`);
    for (const name of UNRECORDED) read.delete(name);
    if (job === "x64_install") assert.ok(read.delete("install_suites"), "each suite is looked up by its own check");
    assert.deepEqual([...read].sort(), [...reads].sort(), job);
    if (build) assert.equal(definition.env.CPU, jobs[JOBS[build].id].env.CPU);
    assert.equal(definition.name, unsplit ?? checks[0]);
    if (definition.strategy?.matrix.include) assert.deepEqual(checks, definition.strategy.matrix.include.map(({ suffix }) => definition.name.replace("${{ matrix.suffix }}", suffix)), job);
    assert.equal(jobs.identity.outputs[`reuse_${job}`], `\${{ steps.reuse.outputs.reuse_${job} }}`);
  }
  assert.equal(jobs[INSTALL.id].strategy.matrix.suite, "${{ fromJSON(needs.identity.outputs.install_suites) }}");
  assert.equal(jobs.identity.outputs.install_suites, "${{ steps.reuse.outputs.install_suites || steps.depth.outputs.install_suites }}");
});

test("the Land gate passes on a run that reused every job and fails on one whose rerun job failed", () => {
  const context = (id, suiteId, name, conclusion, workflow = WORKFLOW) => ({ kind: "check", id, suiteId, app: "github-actions", workflow, event: "pull_request", name, status: "COMPLETED", conclusion });
  const suiteOf = (id, conclusion, workflow = WORKFLOW) => ({ id, app: "github-actions", workflow, event: "pull_request", hasRun: true, status: "COMPLETED", conclusion });
  const judge = (earlier, verify, conclusion) => {
    const contexts = [context(1, 1, "conventions", "SUCCESS", gate.ANCHOR_WORKFLOW)];
    for (const [id, results] of [[10, { x64_verify: earlier }], [20, { ...allSkipped, x64_verify: verify }]]) {
      suite(id, FULL_CI, results).checkRuns.nodes.forEach((check, at) => contexts.push(context(id * 100 + at, id, check.name, check.conclusion)));
    }
    return gate.evaluate({
      labels: ["vouch:trusted", gate.LAND], issue: { state: "linked", numbers: [1] }, visual: { state: "unneeded" }, uiSurface: { state: "unneeded" },
      codex: { head: "a", complete: true, review: { commit_sha: "a", status: "completed", has_any_findings: false } },
      contexts, suites: [suiteOf(1, "SUCCESS", gate.ANCHOR_WORKFLOW), suiteOf(10, earlier), suiteOf(20, conclusion)],
    });
  };
  assert.deepEqual(judge("SUCCESS", "SKIPPED", "SUCCESS"), { state: "success", reasons: [] });
  assert.equal(judge("FAILURE", "SUCCESS", "SUCCESS").state, "success");
  assert.equal(judge("FAILURE", "FAILURE", "FAILURE").state, "failure");
});

test("vouch never re-runs a fork's run that reused every job, and still re-runs one its gate held back", async () => {
  const rerun = async (identity) => {
    const reran = [];
    const checks = [["gate", "success"], ["identity", identity], ...Object.values(JOBS).map(({ checks: [name], unsplit }) => [unsplit ?? name, "skipped"]), [INSTALL.unsplit, "skipped"]];
    const actions = {
      listJobsForWorkflowRun: () => {},
      listWorkflowRuns: async ({ workflow_id }) => ({ data: { workflow_runs: workflow_id === "linux.yml" ? [{ id: 5, status: "completed", conclusion: "success", head_branch: "b", head_repository: { full_name: "fork/ardia" } }] : [] } }),
      reRunWorkflow: async ({ run_id }) => { reran.push(run_id); },
    };
    await vouch.run({
      github: { rest: { actions }, paginate: async () => checks.map(([name, conclusion]) => ({ name, conclusion })) },
      context: { eventName: "pull_request_target", repo: { owner: "o", repo: "r" }, payload: { action: "labeled", label: { name: vouch.RUN_CI }, pull_request: { number: 7, state: "open", head: { sha: SHA, ref: "b", repo: { full_name: "fork/ardia" } } } } },
      core: { info() {}, warning(message) { throw new Error(message); } }, files: { list: "", team: "" }, env: {}, settle: async () => {},
    });
    return reran;
  };
  assert.deepEqual(await rerun("success"), []);
  assert.deepEqual(await rerun("skipped"), [5]);
});

test("the script asks GitHub once and runs everything when the answer is an error, late or unreadable", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "linux-reuse-test-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const { version: VERSION, ...outputs } = FULL_CI;
  const SCOPE = JSON.stringify(outputs);
  const script = join(REPO, "scripts/ci/linux-reuse.mjs");
  const recorded = spawnSync(process.execPath, [script, "--record"], { encoding: "utf8", env: { PATH: dir, SCOPE, VERSION } });
  assert.deepEqual([recorded.status, recorded.stdout], [0, `${record(FULL_CI)}\n`], "recording asks GitHub nothing");
  writeFileSync(join(dir, "gh"), '#!/bin/bash\necho "$1 $2" >>"$DIR/calls"\ncat "$DIR/answer"\n[ "$STATUS" != killed ] || kill -TERM $$\nexit "$STATUS"\n', { mode: 0o755 });
  const run = (body, status = 0) => {
    writeFileSync(join(dir, "answer"), body);
    for (const name of ["calls", "output"]) writeFileSync(join(dir, name), "");
    const result = spawnSync(process.execPath, [script], {
      encoding: "utf8",
      env: {
        PATH: `${dir}:${process.env.PATH}`, DIR: dir, STATUS: String(status), GITHUB_REPOSITORY: "o/r", GITHUB_RUN_ID: "99", GITHUB_OUTPUT: join(dir, "output"),
        PR: "7", HEAD_SHA: SHA, DEFAULT_BRANCH: "main", SCOPE, VERSION,
      },
    });
    assert.equal(result.status, 0, result.stderr);
    assert.equal(readFileSync(join(dir, "calls"), "utf8"), "api graphql\n");
    return { stdout: result.stdout, outputs: Object.fromEntries(readFileSync(join(dir, "output"), "utf8").split("\n").filter(Boolean).map((line) => line.split("="))) };
  };
  const green = suite(10, PACKAGING);
  green.createdAt = new Date().toISOString();
  const answer = JSON.stringify({ data: { repository: repositoryOf([green]) } });
  assert.deepEqual(started(run(answer).outputs, FULL_CI), ["x64_build", ...ARM64, ...installs(NEW_SUITES)]);
  green.workflowRun.file.path = ".github/workflows/kani.yml";
  assert.deepEqual(run(JSON.stringify({ data: { repository: repositoryOf([green]) } })).outputs, {}, "the script checks the workflow file too");
  for (const [body, status] of [["", 1], [answer, "killed"], ["not json", 0], [JSON.stringify({ data: { repository: { pullRequest: null, object: null } } }), 0]]) {
    const failed = run(body, status);
    assert.deepEqual(failed.outputs, {});
    assert.match(failed.stdout, /^::warning::Could not record or look up Linux job scopes/);
  }
});
