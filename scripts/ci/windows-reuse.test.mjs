import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";
import { checksOf, earlierRuns, fingerprints, JOBS, MAX_AGE_MS, QUERY, record, reuse } from "./windows-reuse.mjs";

const YAML = requirePackage("yaml");
const REPO = fileURLToPath(new URL("../../", import.meta.url));
const { concurrency, jobs, name: WORKFLOW } = YAML.parse(readFileSync(join(REPO, ".github/workflows/windows.yml"), "utf8"));
const require = createRequire(import.meta.url);
const gate = require("../../.github/land/gate.cjs");
const vouch = require("../../.github/vouch/vouch.cjs");
const idOf = (job) => `gpui-${job.replace("_", "-")}`;
const KEYS = Object.keys(JOBS);
const X64 = KEYS.filter((job) => job.startsWith("x64"));
const NOW = Date.parse("2026-12-26T12:00:00Z");
const SHA = "a".repeat(40);
const LAND = { full: "true", package_build: "true", arm64_build: "false", version: "0.3.0" };
const FULL_CI = { ...LAND, arm64_build: "true" };
const FAST = { ...LAND, full: "false" };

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
    cancelled: () => false, inputs: { version: "", build: "" },
    needs: { gate: { result: "skipped", outputs: {} }, identity: { result: "success", outputs: { ...scope, ...outputs } } },
  };
  return KEYS.filter((job) => evaluate(jobs[idOf(job)].if, context));
}

const noted = (scope) => {
  const [, title, message] = record(scope).match(/^::notice title=([^:]+)::(.*)$/);
  return [{ title, message }];
};
const raw = (job) => jobs[idOf(job)].name;
const suite = (id, scope, results = {}, { draft = false, notes = noted(scope), age = 60_000, workflow = "Windows", file = { path: ".github/workflows/windows.yml" }, event = "pull_request", total } = {}) => {
  const planned = started({}, scope);
  const nodes = [{ name: `identity${draft ? " (draft)" : ""}`, conclusion: "SUCCESS" }, { name: "gate", conclusion: "SKIPPED" }];
  for (const job of KEYS) {
    const conclusion = job in results ? results[job] : planned.includes(job) ? "SUCCESS" : "SKIPPED";
    const names = conclusion === "SKIPPED" ? [raw(job)] : checksOf(JOBS[job]);
    nodes.push(...names.map((name) => ({ name, conclusion: name in results ? results[name] : conclusion })));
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

test("a label on a commit where every planned job passed starts no job", () => {
  for (const scope of [LAND, FULL_CI, FAST]) {
    assert.ok(started({}, scope).length > 0, "without a lookup every planned job runs");
    assert.deepEqual(runsAfter([suite(10, scope)], scope), []);
  }
});

test("full-ci after a green land run keeps the x64 jobs and runs only arm64", () => {
  assert.deepEqual(runsAfter([suite(10, LAND)], FULL_CI), ["arm64_build", "arm64", "arm64_update"]);
});

test("a wider scope or another version reruns what it changes", () => {
  assert.deepEqual(runsAfter([suite(10, FAST)], LAND), X64, "a build without installers doesn't stand in for a full one");
  assert.deepEqual(runsAfter([suite(10, FULL_CI)], { ...FULL_CI, version: "0.3.1" }), KEYS);
  const draft = suite(10, { ...FAST, package_build: "false" }, {}, { draft: true });
  assert.deepEqual(runsAfter([draft], LAND), X64);
});

test("a job that didn't pass runs again with its build, and its passed siblings don't", () => {
  for (const conclusion of ["FAILURE", "CANCELLED", "TIMED_OUT", "SKIPPED", "NEUTRAL", "STARTUP_FAILURE", null]) {
    for (const job of KEYS) {
      const cpu = KEYS.filter((other) => other.split("_")[0] === job.split("_")[0]);
      const expected = JOBS[job].build ? cpu.filter((other) => other === job || other === JOBS[job].build) : cpu;
      assert.deepEqual(runsAfter([suite(10, FULL_CI, { [job]: conclusion })], FULL_CI), expected, `${job} ${conclusion}`);
    }
    const part = checksOf(JOBS.x64_update)[2];
    assert.deepEqual(runsAfter([suite(10, FULL_CI, { [part]: conclusion })], FULL_CI), ["x64_build", "x64_update"], `${part} ${conclusion}`);
  }
});

test("the newest run that didn't skip a job decides", () => {
  const skipped = Object.fromEntries(KEYS.map((job) => [job, "SKIPPED"]));
  assert.deepEqual(runsAfter([suite(10, LAND), suite(20, LAND, skipped)], LAND), [], "a run that reused everything stays reusable");
  assert.deepEqual(runsAfter([suite(10, LAND), suite(20, LAND, { ...skipped, x64_smoke: "FAILURE", x64_build: "SUCCESS" })], LAND), ["x64_build", "x64_smoke"]);
  assert.deepEqual(runsAfter([suite(10, LAND, { x64_smoke: "FAILURE" }), suite(20, LAND, { ...skipped, x64_build: "SUCCESS", x64_smoke: "SUCCESS" })], LAND), [], "passes from two runs add up");
  const unnamed = suite(20, LAND, skipped);
  unnamed.checkRuns.nodes.find((check) => check.name === raw("x64_update")).conclusion = "CANCELLED";
  assert.deepEqual(runsAfter([suite(10, LAND), unnamed], LAND), ["x64_build", "x64_update"], "a matrix cancelled before it split into parts isn't skipped");
});

test("no mix of earlier results lets a job wait for a build that doesn't run, or reuses a job that never passed", () => {
  const results = ["SUCCESS", "FAILURE", "SKIPPED"];
  const mixes = X64.reduce((all, job) => all.flatMap((mix) => results.map((result) => ({ ...mix, [job]: result }))), [{}]);
  let reusedSomething = 0;
  for (const older of mixes) {
    for (const newer of mixes) {
      const outputs = reuse({ runs: runsOf([suite(10, LAND, older), suite(20, LAND, newer)]), scope: LAND });
      const ran = started(outputs, LAND);
      const why = JSON.stringify({ older, newer, ran });
      for (const job of X64) {
        const result = newer[job] === "SKIPPED" ? older[job] : newer[job];
        if (!ran.includes(job)) {
          reusedSomething += 1;
          assert.equal(result, "SUCCESS", why);
          assert.equal((newer[job] === "SKIPPED" ? older : newer).x64_build, "SUCCESS", `its own build passed too: ${why}`);
        }
        if (job !== "x64_build" && ran.includes(job)) assert.ok(ran.includes("x64_build"), why);
      }
    }
  }
  assert.ok(reusedSomething > 100);
});

test("unclear scope answers reuse nothing", () => {
  for (const name of ["full", "package_build", "arm64_build", "version"]) {
    for (const value of ["", undefined]) {
      const scope = { ...FULL_CI, [name]: value };
      for (const job of KEYS.filter((key) => JOBS[key].reads.includes(name))) {
        assert.equal(fingerprints(scope)[job], undefined);
        assert.equal(reuse({ runs: runsOf([suite(10, FULL_CI, {}, { notes: noted(scope) })]), scope })[`reuse_${job}`], undefined, `${job} ${name}=${value}`);
      }
    }
  }
});

test("a run whose scope can't be read is never reused", () => {
  const [note] = noted(LAND);
  for (const [why, notes] of [
    ["no notice", []], ["two records", [note, note]], ["an empty record", [{ ...note, message: "" }]],
    ["a cut-off record", [{ ...note, message: note.message.slice(0, 15) }]], ["another title", [{ ...note, title: "GPUI job scopes" }]],
  ]) assert.deepEqual(runsAfter([suite(10, LAND, {}, { notes })], LAND), X64, why);
  assert.ok(record(LAND).length < 4096, "the runner cuts longer notices");
});

test("a run counts only for this pull request's commit, base and last day", () => {
  assert.equal(runsOf([suite(10, LAND)]).length, 1);
  for (const [why, suites, options] of [
    ["another workflow", [suite(10, LAND, {}, { workflow: "GPUI" })]],
    ["a manual run", [suite(10, LAND, {}, { event: "workflow_dispatch" })]],
    ["this run", [suite(99, LAND)]],
    ["over a day old", [suite(10, LAND, {}, { age: MAX_AGE_MS + 1 })]],
    ["a stacked base", [suite(10, LAND)], { base: "stack/a" }],
    ["a base changed since", [suite(10, LAND)], { changes: [new Date(NOW - 30_000).toISOString()] }],
    ["a newer head", [suite(10, LAND)], { head: "b".repeat(40) }],
    ["a second pull request on the commit", [suite(10, LAND)], { pulls: [{ number: 7, headRefOid: SHA }, { number: 8, headRefOid: SHA }] }],
    ["suites that weren't all read", [suite(10, LAND)], { totalSuites: 101 }],
    ["checks that weren't all read", [suite(10, LAND, {}, { total: 41 })]],
  ]) assert.deepEqual(runsOf(suites, options), [], why);
});

test("a run named Windows from another workflow file, or from an unknown one, reuses nothing", () => {
  for (const file of [{ path: ".github/workflows/kani.yml" }, { path: "" }, {}, null]) {
    const posing = suite(20, LAND, {}, { file });
    assert.deepEqual(runsOf([posing]), [], JSON.stringify(file));
    assert.deepEqual(runsOf([suite(10, LAND), posing]), [], `${JSON.stringify(file)} after a real run`);
  }
  const other = suite(20, LAND, {}, { workflow: "Kani", file: { path: ".github/workflows/kani.yml" } });
  assert.deepEqual(runsOf([suite(10, LAND), other]).map((run) => run.id), [10], "a workflow with its own name changes nothing");
});

test("the lookup runs only for a label's first attempt, and every pull request run records its scopes", () => {
  const { steps, permissions, name } = jobs.identity;
  const step = steps.find((item) => item.id === "reuse");
  const runs = (event_name, action, run_attempt = 1) => evaluate(step.if, { github: { event_name, run_attempt, event: { action } } });
  assert.equal(runs("pull_request", "labeled"), true);
  assert.equal(runs("pull_request", "labeled", 2), false, "Re-run all jobs runs everything");
  for (const action of ["opened", "synchronize", "reopened", "ready_for_review"]) assert.equal(runs("pull_request", action), false, action);
  for (const event of ["push", "workflow_dispatch"]) assert.equal(runs(event), false, event);
  const recorder = steps.find((item) => item.run === "node default-branch/scripts/ci/windows-reuse.mjs --record");
  assert.equal(recorder.if, "github.event_name == 'pull_request'");
  for (const item of [step, recorder]) {
    assert.equal(item["continue-on-error"], true);
    assert.equal(item.env.SCOPE, "${{ toJSON(steps.depth.outputs) }}");
    assert.equal(item.env.VERSION, "${{ steps.identity.outputs.version }}");
    assert.ok(steps.indexOf(item) > steps.findIndex((other) => other.id === "depth"));
  }
  assert.match(QUERY, new RegExp(`checkName: "${name.split("$")[0]}"`));
  assert.equal(permissions.checks, "read");
  assert.equal(step.run, "node default-branch/scripts/ci/windows-reuse.mjs");
  const checkouts = steps.filter((item) => item.uses?.startsWith("actions/checkout@"));
  const [own, pinned] = checkouts;
  assert.equal(checkouts.length, 2);
  assert.deepEqual([own.with.ref, own.with.path, own.if], [undefined, undefined, undefined], "planning reads this run's own commit");
  assert.doesNotMatch(own.with["sparse-checkout"], /reuse/);
  assert.deepEqual([pinned.with.ref, pinned.with.path, pinned.if], ["${{ github.event.repository.default_branch }}", "default-branch", "github.event_name == 'pull_request'"]);
  assert.deepEqual(pinned.with["sparse-checkout"].trim().split("\n"), ["/scripts/ci/check-reuse.mjs", "/scripts/ci/windows-reuse.mjs"]);
  assert.equal(pinned["continue-on-error"], true, "a failed checkout costs the lookup, not the run");
  assert.ok(steps.indexOf(pinned) > steps.findIndex((item) => item.id === "depth") && steps.indexOf(pinned) < steps.indexOf(recorder));
});

test("every identity output a job reads decides whether it can be reused, except the ones that differ in every run", () => {
  const PER_RUN = ["build", "started"];
  const waiting = Object.keys(jobs).filter((id) => jobs[id].steps.some((step) => step.env?.BINS));
  assert.deepEqual(KEYS.filter((job) => JOBS[job].build).map(idOf).sort(), waiting.sort(), "each job that waits for binaries names its build");
  for (const job of KEYS) {
    const definition = jobs[idOf(job)];
    const read = new Set([...JSON.stringify(definition).matchAll(/needs\.identity\.outputs\.(\w+)/g)].map(([, name]) => name));
    assert.ok(read.delete(`reuse_${job}`), `${job} skips when it can be reused`);
    for (const name of PER_RUN) read.delete(name);
    assert.deepEqual([...read].sort(), [...JOBS[job].reads].sort(), job);
    if (JOBS[job].build) assert.equal(idOf(JOBS[job].build), `gpui-${definition.env.SLUG}-build`);
    assert.deepEqual(checksOf(JOBS[job]), (definition.strategy?.matrix.shard ?? [""]).map((shard) => definition.name.replace("${{ matrix.shard }}", shard)), job);
    assert.equal(jobs.identity.outputs[`reuse_${job}`], `\${{ steps.reuse.outputs.reuse_${job} }}`);
  }
});

test("the Land gate passes on a run that reused every job and fails on one whose rerun job failed", () => {
  const context = (id, suiteId, name, conclusion, workflow = WORKFLOW) => ({ kind: "check", id, suiteId, app: "github-actions", workflow, event: "pull_request", name, status: "COMPLETED", conclusion });
  const suiteOf = (id, conclusion, workflow = WORKFLOW) => ({ id, app: "github-actions", workflow, event: "pull_request", hasRun: true, status: "COMPLETED", conclusion });
  const judge = (earlier, smoke, conclusion) => {
    const skipped = Object.fromEntries(KEYS.map((job) => [job, "SKIPPED"]));
    const contexts = [context(1, 1, "conventions", "SUCCESS", gate.ANCHOR_WORKFLOW)];
    for (const [id, results] of [[10, { x64_smoke: earlier }], [20, { ...skipped, x64_smoke: smoke }]]) {
      suite(id, LAND, results).checkRuns.nodes.forEach((check, at) => contexts.push(context(id * 100 + at, id, check.name, check.conclusion)));
    }
    const verdict = {
      labels: ["vouch:trusted", gate.LAND], issue: { state: "linked", numbers: [1] }, visual: { state: "unneeded" }, uiSurface: { state: "unneeded" },
      codex: { head: "a", complete: true, review: { commit_sha: "a", status: "completed", has_any_findings: false } },
      contexts, suites: [suiteOf(1, "SUCCESS", gate.ANCHOR_WORKFLOW), suiteOf(10, earlier), suiteOf(20, conclusion)],
    };
    const latest = gate.latestContexts(contexts, verdict.suites).filter((one) => one.workflow === WORKFLOW);
    assert.ok(latest.length > 0 && latest.every((one) => one.suiteId === 20), "only the newest run counts");
    return gate.evaluate(verdict);
  };
  assert.deepEqual(judge("SUCCESS", "SKIPPED", "SUCCESS"), { state: "success", reasons: [] });
  assert.equal(judge("FAILURE", "SUCCESS", "SUCCESS").state, "success");
  assert.equal(judge("FAILURE", "FAILURE", "FAILURE").state, "failure");
});

test("vouch never re-runs a fork's run that reused every job, and still re-runs one its gate held back", async () => {
  const rerun = async (identity) => {
    const reran = [];
    const checks = [["gate", "success"], ["identity", identity], ["source", "skipped"], ...KEYS.map((job) => [raw(job), "skipped"])];
    const listJobsForWorkflowRun = () => {};
    const actions = {
      listJobsForWorkflowRun,
      listWorkflowRuns: async ({ workflow_id }) => ({ data: { workflow_runs: workflow_id === "windows.yml" ? [{ id: 5, status: "completed", conclusion: "success", head_branch: "b", head_repository: { full_name: "fork/ardia" } }] : [] } }),
      reRunWorkflow: async ({ run_id }) => { reran.push(run_id); },
    };
    await vouch.run({
      github: { rest: { actions }, paginate: async () => checks.map(([name, conclusion]) => ({ name, conclusion })) },
      context: { eventName: "pull_request_target", repo: { owner: "o", repo: "r" }, payload: { action: "labeled", label: { name: vouch.RUN_CI }, pull_request: { number: 7, state: "open", head: { sha: SHA, ref: "b", repo: { full_name: "fork/ardia" } } } } },
      core: { info() {}, warning(message) { throw new Error(message); } }, files: { list: "", team: "" }, env: {}, settle: async () => {},
    });
    return reran;
  };
  assert.ok(vouch.GATED_WORKFLOWS.includes("windows.yml"));
  assert.deepEqual(await rerun("success"), []);
  assert.deepEqual(await rerun("skipped"), [5]);
});

test("only a manual run without a version off main replaces the one before it", () => {
  const fill = (text, context) => String(text).replace(/\$\{\{(.*?)\}\}/g, (_, expression) => evaluate(expression, context));
  const run = (event_name, ref, version, run_id, build = "everything") => {
    const context = { github: { event_name, ref, run_id, workflow: "Windows", event: { pull_request: { draft: false } } }, inputs: { version, build } };
    return { group: fill(concurrency.group, context), cancels: fill(concurrency["cancel-in-progress"], context) };
  };
  const branch = "refs/heads/fix/a";
  assert.deepEqual(run("workflow_dispatch", branch, "", 1), run("workflow_dispatch", branch, "", 2));
  assert.equal(run("workflow_dispatch", branch, "", 1).cancels, "true");
  assert.notEqual(run("workflow_dispatch", branch, "", 1).group, run("workflow_dispatch", "refs/heads/fix/b", "", 2).group);
  for (const [event, ref, version] of [["workflow_dispatch", "refs/heads/main", ""], ["workflow_dispatch", "refs/heads/main", "1.2.3"], ["workflow_dispatch", branch, "1.2.3"], ["workflow_call", branch, "1.2.3"]]) {
    const [first, second] = [1, 2].map((id) => run(event, ref, version, id));
    assert.notEqual(first.group, second.group, `${event} ${ref} ${version}`);
    assert.equal(first.cancels, "false", `${event} ${ref} ${version}`);
  }
  assert.equal(run("push", "refs/heads/main", "", 1).cancels, "false");
  assert.equal(run("pull_request", "refs/pull/7/merge", "", 1).cancels, "true");
});

test("the script asks GitHub once and runs everything when the answer is an error or unreadable", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "windows-reuse-test-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const { version: VERSION, ...outputs } = LAND;
  const SCOPE = JSON.stringify(outputs);
  const script = join(REPO, "scripts/ci/windows-reuse.mjs");
  const recording = spawnSync(process.execPath, [script, "--record"], { encoding: "utf8", env: { PATH: dir, SCOPE, VERSION } });
  assert.deepEqual([recording.status, recording.stdout], [0, `${record(LAND)}\n`], "recording asks GitHub nothing");
  writeFileSync(join(dir, "gh"), '#!/bin/bash\necho "$1 $2" >>"$DIR/calls"\ncat "$DIR/answer"\nexit "$STATUS"\n', { mode: 0o755 });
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
  const green = suite(10, LAND, { x64_smoke: "FAILURE" });
  green.createdAt = new Date().toISOString();
  assert.deepEqual(started(run(JSON.stringify({ data: { repository: repositoryOf([green]) } })).outputs, LAND), ["x64_build", "x64_smoke"]);
  green.workflowRun.file.path = ".github/workflows/kani.yml";
  assert.deepEqual(run(JSON.stringify({ data: { repository: repositoryOf([green]) } })).outputs, {}, "the script checks the workflow file too");
  for (const [body, status] of [["", 1], ["not json", 0], [JSON.stringify({ data: { repository: { pullRequest: null, object: null } } }), 0]]) {
    const failed = run(body, status);
    assert.deepEqual(failed.outputs, {});
    assert.match(failed.stdout, /^::warning::Could not record or look up Windows job scopes/);
  }
});
