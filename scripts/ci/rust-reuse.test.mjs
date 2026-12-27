import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";
import { earlierRuns, fingerprints, JOBS, MAX_AGE_MS, QUERY, record, reuse } from "./rust-reuse.mjs";

const YAML = requirePackage("yaml");
const REPO = fileURLToPath(new URL("../../", import.meta.url));
const { jobs, name: WORKFLOW } = YAML.parse(readFileSync(join(REPO, ".github/workflows/rust.yml"), "utf8"));
const { steps, outputs: OUTPUTS, name: SCOPE_JOB, permissions } = jobs.changes;
const require = createRequire(import.meta.url);
const gate = require("../../.github/land/gate.cjs");
const vouch = require("../../.github/vouch/vouch.cjs");
const NOW = Date.parse("2026-12-27T12:00:00Z");
const SHA = "a".repeat(40);
const ALL = Object.keys(JOBS);
const LAND_ONLY = ["core_boringssl", "core_macos"];
const EVERY_PR = ALL.filter((job) => !LAND_ONLY.includes(job));
const FILTERS = Object.keys(YAML.parse(steps.find((step) => step.id === "filter").with.filters));
const scopeOf = (...touched) => Object.fromEntries(FILTERS.map((name) => [name, String(touched.includes(name))]));
const CORE = scopeOf("core_linux", "core_macos", "core_windows", "update_helper");
const DIRECT = scopeOf(...FILTERS);
const HELPER = scopeOf("core_linux", "update_helper");

const evaluate = (expression, context) =>
  new Function(...Object.keys(context), `return ${String(expression).replace(/^\$\{\{|\}\}$/g, "")}`)(...Object.values(context));

function started(reused, scope, { land = true, outcome = "success" } = {}) {
  const context = { steps: { labels: { outputs: { land: String(land) } }, filter: { outcome, outputs: scope }, reuse: { outputs: reused } } };
  const outputs = Object.fromEntries(Object.entries(OUTPUTS).map(([name, value]) => [name, String(evaluate(value, context) ?? "")]));
  return ALL.filter((job) => evaluate(jobs[JOBS[job].id].if, { cancelled: () => false, needs: { changes: { result: "success", outputs } } }));
}

const noted = (scope) => {
  const [, title, message] = record(scope).match(/^::notice title=([^:]+)::(.*)$/);
  return [{ title, message }];
};
const suite = (id, scope, results = {}, { land = false, notes = noted(scope), age = 60_000, workflow = "Rust", file = { path: ".github/workflows/rust.yml" }, event = "pull_request", total } = {}) => {
  const planned = started({}, scope, { land });
  const nodes = [{ name: "gate", conclusion: "SKIPPED" }, { name: SCOPE_JOB, conclusion: "SUCCESS" }];
  for (const job of ALL) nodes.push({ name: JOBS[job].check, conclusion: job in results ? results[job] : planned.includes(job) ? "SUCCESS" : "SKIPPED" });
  return {
    createdAt: new Date(NOW - age).toISOString(),
    workflowRun: { databaseId: id, event, file, workflow: { name: workflow } },
    checkRuns: { totalCount: total ?? nodes.length, nodes },
    ready: { nodes: [{ annotations: { nodes: notes } }] },
    draft: { nodes: [] },
  };
};
const repositoryOf = (suites, { base = "main", changes = [], pulls = [{ number: 7, headRefOid: SHA }], head = SHA, totalSuites } = {}) => ({
  pullRequest: { headRefOid: head, baseRefName: base, timelineItems: { nodes: changes.map((createdAt) => ({ createdAt })) } },
  object: { associatedPullRequests: { totalCount: pulls.length, nodes: pulls }, checkSuites: { totalCount: totalSuites ?? suites.length, nodes: suites } },
});
const runsOf = (suites, options) => earlierRuns({ repository: repositoryOf(suites, options), sha: SHA, number: 7, defaultBranch: "main", runId: 99, now: NOW });
const runsAfter = (suites, scope, options) => started(reuse({ runs: runsOf(suites, options), scope }), scope);
const allSkipped = Object.fromEntries(ALL.map((job) => [job, "SKIPPED"]));

test("a label after a green pull request run starts only the BoringSSL and Mac jobs that waited for it", () => {
  assert.deepEqual(started({}, CORE, { land: false }), EVERY_PR);
  assert.deepEqual(started({}, CORE), ALL, "without a lookup every job runs");
  assert.deepEqual(runsAfter([suite(10, CORE)], CORE), LAND_ONLY);
});

test("a label on a commit where every planned job passed starts no job", () => {
  assert.deepEqual(runsAfter([suite(10, DIRECT)], DIRECT), [], "a direct edit already ran the BoringSSL and Mac jobs");
  assert.deepEqual(runsAfter([suite(10, HELPER)], HELPER), started({}, HELPER).filter((job) => job === "core_boringssl"));
  assert.deepEqual(runsAfter([suite(10, CORE), suite(20, CORE, { ...allSkipped, core_boringssl: "SUCCESS", core_macos: "SUCCESS" }, { land: true })], CORE), [], "full-ci after land");
  assert.deepEqual(runsAfter([suite(10, CORE, {}, { land: true }), suite(20, CORE, allSkipped, { land: true })], CORE), [], "a run that reused everything stays reusable");
});

test("a job that didn't pass runs again, and the ones that did don't", () => {
  for (const conclusion of ["FAILURE", "CANCELLED", "TIMED_OUT", "SKIPPED", "NEUTRAL", "STARTUP_FAILURE", "STALE", null]) {
    for (const job of ALL) assert.deepEqual(runsAfter([suite(10, DIRECT, { [job]: conclusion })], DIRECT), [job], `${job} ${conclusion}`);
  }
  const missing = suite(10, DIRECT);
  missing.checkRuns.nodes = missing.checkRuns.nodes.filter(({ name }) => name !== JOBS.core_windows.check);
  missing.checkRuns.totalCount = missing.checkRuns.nodes.length;
  assert.deepEqual(runsAfter([missing], DIRECT), ["core_windows"], "a job the run never listed");
});

test("the newest run that didn't skip a job decides", () => {
  const failed = suite(20, DIRECT, { ...allSkipped, core_linux: "FAILURE" });
  assert.deepEqual(runsAfter([suite(10, DIRECT), failed], DIRECT), ["core_linux"]);
  assert.deepEqual(runsAfter([suite(10, DIRECT), suite(20, DIRECT, { ...allSkipped, core_linux: null })], DIRECT), ["core_linux"], "still running");
  assert.deepEqual(runsAfter([suite(10, DIRECT), failed, suite(30, DIRECT, { ...allSkipped, core_linux: "SUCCESS" })], DIRECT), []);
});

test("a changed scope runs exactly the jobs that read it", () => {
  for (const name of FILTERS) {
    const readers = ALL.filter((job) => JOBS[job].reads.includes(name));
    assert.ok(readers.length, name);
    const earlier = suite(10, DIRECT, {}, { notes: noted({ ...DIRECT, [name]: "false" }) });
    assert.deepEqual(runsAfter([earlier], DIRECT), readers, name);
  }
});

test("an unreadable scope, now or in the earlier run, reuses nothing it could change", () => {
  for (const name of FILTERS) {
    for (const value of ["", undefined, null, "maybe"]) {
      const scope = { ...DIRECT, [name]: value };
      const outputs = reuse({ runs: runsOf([suite(10, DIRECT, {}, { notes: noted(scope) })]), scope });
      const readers = ALL.filter((job) => JOBS[job].reads.includes(name));
      for (const job of readers) assert.equal(fingerprints(scope)[job], undefined, `${job} ${name}=${value}`);
      assert.deepEqual(Object.keys(outputs), ALL.filter((job) => !readers.includes(job)).map((job) => `reuse_${job}`), `${name}=${value}`);
    }
  }
  assert.deepEqual(reuse({ runs: runsOf([suite(10, DIRECT)]), scope: {} }), {});
  const [note] = noted(DIRECT);
  for (const [why, notes] of [
    ["no notice", []], ["two records", [note, note]], ["an empty record", [{ ...note, message: "" }]],
    ["a cut-off record", [{ ...note, message: note.message.slice(0, 12) }]], ["another title", [{ ...note, title: "Linux job scopes" }]],
  ]) assert.deepEqual(runsAfter([suite(10, DIRECT, {}, { notes })], DIRECT), ALL, why);
  assert.ok(record(DIRECT).length < 4096, "the runner cuts longer notices");
});

test("a run counts only for this pull request's commit, base and last day", () => {
  assert.equal(runsOf([suite(10, DIRECT)]).length, 1);
  for (const [why, suites, options] of [
    ["another workflow", [suite(10, DIRECT, {}, { workflow: "Linux" })]],
    ["a push run", [suite(10, DIRECT, {}, { event: "push" })]],
    ["this run", [suite(99, DIRECT)]],
    ["over a day old", [suite(10, DIRECT, {}, { age: MAX_AGE_MS + 1 })]],
    ["a stacked base", [suite(10, DIRECT)], { base: "stack/a" }],
    ["a base changed since", [suite(10, DIRECT)], { changes: [new Date(NOW - 30_000).toISOString()] }],
    ["a newer head", [suite(10, DIRECT)], { head: "b".repeat(40) }],
    ["a second pull request on the commit", [suite(10, DIRECT)], { pulls: [{ number: 7, headRefOid: SHA }, { number: 8, headRefOid: SHA }] }],
    ["suites that weren't all read", [suite(10, DIRECT)], { totalSuites: 101 }],
    ["checks that weren't all read", [suite(10, DIRECT, {}, { total: 41 })]],
  ]) {
    assert.deepEqual(runsOf(suites, options), [], why);
    assert.deepEqual(runsAfter(suites, DIRECT, options), ALL, why);
  }
});

test("a run named Rust from another workflow file, or from an unknown one, reuses nothing", () => {
  assert.match(QUERY, /workflowRun \{[^}]*file \{ path \}/);
  for (const file of [{ path: ".github/workflows/kani.yml" }, { path: "" }, {}, null, undefined]) {
    const posing = suite(20, DIRECT, {}, { file: file ?? null });
    if (file === undefined) delete posing.workflowRun.file;
    assert.deepEqual(runsAfter([posing], DIRECT), ALL, JSON.stringify(file));
    assert.deepEqual(runsAfter([suite(10, DIRECT), posing], DIRECT), ALL, `${JSON.stringify(file)} after a real run`);
  }
  assert.deepEqual(runsAfter([suite(10, DIRECT), suite(20, DIRECT, {}, { workflow: "Kani", file: { path: ".github/workflows/kani.yml" } })], DIRECT), [], "a workflow with its own name changes nothing");
});

test("the lookup runs only for a label's first attempt with a readable scope, and every pull request run records its own", () => {
  const lookup = steps.find((step) => step.id === "reuse");
  const recorder = steps.find((step) => step.run === "node scripts/ci/rust-reuse.mjs --record");
  assert.equal(lookup.run, "node scripts/ci/rust-reuse.mjs");
  const runs = (step, event_name, action, { run_attempt = 1, outcome = "success" } = {}) =>
    evaluate(step.if, { github: { event_name, run_attempt, event: { action } }, steps: { filter: { outcome } } });
  assert.equal(runs(lookup, "pull_request", "labeled"), true);
  assert.equal(runs(lookup, "pull_request", "labeled", { run_attempt: 2 }), false, "Re-run all jobs runs everything");
  for (const action of ["opened", "synchronize", "reopened"]) assert.equal(runs(lookup, "pull_request", action), false, action);
  for (const action of ["opened", "synchronize", "reopened", "labeled"]) assert.equal(runs(recorder, "pull_request", action), true, action);
  for (const step of [lookup, recorder]) {
    assert.equal(runs(step, "push"), false);
    for (const outcome of ["failure", "skipped", "cancelled"]) assert.equal(runs(step, "pull_request", "labeled", { outcome }), false, `the path filter's ${outcome}`);
    assert.equal(step["continue-on-error"], true);
    assert.equal(step.env.SCOPE, "${{ toJSON(steps.filter.outputs) }}");
    assert.ok(steps.indexOf(step) > steps.findIndex(({ id }) => id === "filter"));
  }
  assert.deepEqual(started({}, {}, { land: false, outcome: "failure" }), ALL, "a failed path filter runs everything");
  assert.equal(lookup["timeout-minutes"], 3);
  assert.equal(lookup.env.HEAD_SHA, "${{ github.event.pull_request.head.sha }}");
  assert.ok(QUERY.includes(`checkName: "${SCOPE_JOB}"`));
  assert.equal(permissions.checks, "read");
});

test("a pull request runs the default branch's reuse scripts, never its own, and a push keeps its own commit for the path filter", () => {
  const checkouts = (event_name) => steps.filter((step) => step.uses?.startsWith("actions/checkout@") && evaluate(step.if ?? "true", { github: { event_name } }));
  const [pinned, ...others] = checkouts("pull_request");
  assert.deepEqual(others, []);
  assert.equal(pinned.with.ref, "${{ github.event.repository.default_branch }}");
  assert.deepEqual([pinned.with.repository, pinned.with.path, pinned.with["persist-credentials"]], [undefined, undefined, false]);
  assert.deepEqual(pinned.with["sparse-checkout"].trim().split("\n"), ["/scripts/ci/check-reuse.mjs", "/scripts/ci/rust-reuse.mjs"]);
  assert.equal(pinned["continue-on-error"], true, "a failed checkout costs the lookup, not the run");
  assert.ok(steps.indexOf(pinned) < steps.findIndex((step) => step.run?.includes("rust-reuse.mjs")));
  const [pushed, ...rest] = checkouts("push");
  assert.deepEqual([rest, pushed.with.ref, pushed["continue-on-error"]], [[], undefined, undefined]);
});

test("without the scripts on the default branch the steps fail, save nothing and every job runs", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "rust-reuse-missing-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const output = join(dir, "output");
  writeFileSync(output, "");
  for (const step of steps.filter((step) => step.run?.includes("rust-reuse.mjs"))) {
    const result = spawnSync("bash", ["-ec", step.run], { cwd: dir, encoding: "utf8", env: { ...process.env, GITHUB_OUTPUT: output, SCOPE: JSON.stringify(DIRECT) } });
    assert.notEqual(result.status, 0);
    assert.match(result.stderr, /Cannot find module/);
    assert.equal(step["continue-on-error"], true);
  }
  assert.equal(readFileSync(output, "utf8"), "");
  assert.deepEqual(started({}, DIRECT), ALL);
});

test("every job has its own check, and every path filter that can start it decides whether it can be reused", () => {
  assert.deepEqual(ALL.map((job) => JOBS[job].id).sort(), Object.keys(jobs).filter((id) => !["gate", "changes"].includes(id)).sort());
  assert.equal(new Set(ALL.map((job) => JOBS[job].check)).size, ALL.length);
  for (const [job, { id, check, reads }] of Object.entries(JOBS)) {
    const { if: condition, ...body } = jobs[id];
    assert.equal(body.name, check);
    assert.equal(body.strategy, undefined, `${id} is one check`);
    assert.equal(OUTPUTS[`reuse_${job}`], `\${{ steps.reuse.outputs.reuse_${job} }}`);
    const read = new Set([...condition.matchAll(/needs\.changes\.outputs\.(\w+)/g)].map(([, name]) => name));
    assert.ok(read.delete(`reuse_${job}`), `${id} skips when it can be reused`);
    const filters = new Set([...read].flatMap((name) => [...OUTPUTS[name].matchAll(/steps\.filter\.outputs\.(\w+)/g)].map(([, filter]) => filter)));
    assert.deepEqual([...filters].sort(), reads, id);
    assert.doesNotMatch(JSON.stringify(body), /needs\.changes\.outputs|github\.event\.(?:label|action|pull_request)|\/labels\b/, `${id} does the same work with and without a label`);
  }
});

test("no job waits for another or hands it an artifact, so each can be reused on its own", () => {
  for (const { id } of Object.values(JOBS)) {
    assert.equal(jobs[id].needs, "changes", id);
    assert.doesNotMatch(JSON.stringify(jobs[id]), /upload-artifact|download-artifact|actions\/artifacts|gh run download/, `${id} needs a build in JOBS once it shares files`);
  }
});

test("the Land gate passes on a run that reused jobs and fails on one whose rerun job failed", () => {
  const context = (id, suiteId, name, conclusion, workflow = WORKFLOW) => ({ kind: "check", id, suiteId, app: "github-actions", workflow, event: "pull_request", name, status: "COMPLETED", conclusion });
  const suiteOf = (id, conclusion, workflow = WORKFLOW) => ({ id, app: "github-actions", workflow, event: "pull_request", hasRun: true, status: "COMPLETED", conclusion });
  const judge = (earlier, later, conclusion) => {
    const contexts = [context(1, 1, "conventions", "SUCCESS", gate.ANCHOR_WORKFLOW)];
    for (const [id, results] of [[10, { core_linux: earlier }], [20, { ...allSkipped, core_linux: later }]]) {
      suite(id, DIRECT, results).checkRuns.nodes.forEach((check, at) => contexts.push(context(id * 100 + at, id, check.name, check.conclusion)));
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
  const rerun = async (scope) => {
    const reran = [];
    const checks = [["gate", "success"], [SCOPE_JOB, scope], ...ALL.map((job) => [JOBS[job].check, "skipped"])];
    const actions = {
      listJobsForWorkflowRun: () => {},
      listWorkflowRuns: async ({ workflow_id }) => ({ data: { workflow_runs: workflow_id === "rust.yml" ? [{ id: 5, status: "completed", conclusion: "success", head_branch: "b", head_repository: { full_name: "fork/ardia" } }] : [] } }),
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
  const dir = mkdtempSync(join(tmpdir(), "rust-reuse-test-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const SCOPE = JSON.stringify({ ...CORE, changes: '["core_linux"]', core_linux_count: "3" });
  const script = join(REPO, "scripts/ci/rust-reuse.mjs");
  const recorded = spawnSync(process.execPath, [script, "--record"], { encoding: "utf8", env: { PATH: dir, SCOPE } });
  assert.deepEqual([recorded.status, recorded.stdout], [0, `${record(CORE)}\n`], "recording asks GitHub nothing");
  writeFileSync(join(dir, "gh"), '#!/bin/bash\necho "$1 $2" >>"$DIR/calls"\ncat "$DIR/answer"\n[ "$STATUS" != killed ] || kill -TERM $$\nexit "$STATUS"\n', { mode: 0o755 });
  const run = (body, { status = 0, scope = SCOPE } = {}) => {
    writeFileSync(join(dir, "answer"), body);
    for (const name of ["calls", "output"]) writeFileSync(join(dir, name), "");
    const result = spawnSync(process.execPath, [script], {
      encoding: "utf8",
      env: {
        PATH: `${dir}:${process.env.PATH}`, DIR: dir, STATUS: String(status), GITHUB_REPOSITORY: "o/r", GITHUB_RUN_ID: "99", GITHUB_OUTPUT: join(dir, "output"),
        PR: "7", HEAD_SHA: SHA, DEFAULT_BRANCH: "main", SCOPE: scope,
      },
    });
    assert.equal(result.status, 0, result.stderr);
    const outputs = Object.fromEntries(readFileSync(join(dir, "output"), "utf8").split("\n").filter(Boolean).map((line) => line.split("=")));
    return { stdout: result.stdout, calls: readFileSync(join(dir, "calls"), "utf8"), outputs };
  };
  const green = suite(10, CORE);
  green.createdAt = new Date().toISOString();
  const answer = JSON.stringify({ data: { repository: repositoryOf([green]) } });
  const found = run(answer);
  assert.equal(found.calls, "api graphql\n");
  assert.deepEqual(started(found.outputs, CORE), LAND_ONLY);
  const posing = structuredClone(green);
  posing.workflowRun.file.path = ".github/workflows/kani.yml";
  assert.deepEqual(run(JSON.stringify({ data: { repository: repositoryOf([posing]) } })).outputs, {}, "the script checks the workflow file too");
  const noCommit = JSON.stringify({ data: { repository: { pullRequest: null, object: null } } });
  for (const [body, options] of [["", { status: 1 }], [answer, { status: 1 }], [answer, { status: "killed" }], ["not json"], [noCommit], [answer, { scope: "" }], [answer, { scope: "null" }]]) {
    const failed = run(body, options);
    assert.deepEqual(failed.outputs, {});
    assert.deepEqual(started(failed.outputs, CORE), ALL);
    assert.match(failed.stdout, /^::warning::Could not record or look up Rust job scopes/);
  }
});
