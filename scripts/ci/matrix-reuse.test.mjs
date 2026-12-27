import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";
import { earlierRuns, MAX_AGE_MS, queryFor } from "./check-reuse.mjs";
import { ciJobs, PR_BLOCKING_SUITES, readRegistry } from "./kani.mjs";
import { record, remaining, WORKFLOWS } from "./matrix-reuse.mjs";

const YAML = requirePackage("yaml");
const REPO = fileURLToPath(new URL("../../", import.meta.url));
const require = createRequire(import.meta.url);
const gate = require("../../.github/land/gate.cjs");
const vouch = require("../../.github/vouch/vouch.cjs");
const FILES = { kani: ["kani.yml", "plan", "prove", "jobs"], fixtures: ["linux-engine-fixtures.yml", "scope", "checks", "shards"] };
const docs = Object.fromEntries(Object.entries(FILES).map(([kind, [file]]) => [kind, YAML.parse(readFileSync(join(REPO, ".github/workflows", file), "utf8"))]));
const NOW = Date.parse("2026-12-26T12:00:00Z");
const SHA = "a".repeat(40);

const { suites } = readRegistry();
const ALL = ciJobs(suites);
const BLOCKING = ciJobs(suites.filter((suite) => PR_BLOCKING_SUITES.has(suite.name)));
const KANI = { matrix: ALL, only: "" };
const FULL = { matrix: [1, 2, 3, 4, 5], only: "" };
const ONE = { matrix: [1], only: "engine/ardiacore-linux/tests/test_cast.py" };
const WAITING = { matrix: [], only: "" };

const checksOf = (kind, scope) => WORKFLOWS[kind].groups(scope).flatMap(({ checks }) => checks);
const noted = (kind, scope) => {
  const [, title, message] = record(kind, scope).match(/^::notice title=([^:]+)::(.+)$/);
  return [{ title: "", message: "another notice" }, { title, message }];
};
function suite(kind, id, scope, conclusions = {}, { notes = noted(kind, scope), age = 60_000, event = "pull_request", workflow = WORKFLOWS[kind].workflow, file = { path: `.github/workflows/${FILES[kind][0]}` } } = {}) {
  const ran = checksOf(kind, scope);
  const results = { [WORKFLOWS[kind].scopeJob]: "SUCCESS", ...(ran.length ? {} : { [docs[kind].jobs[FILES[kind][2]].name]: "SKIPPED" }), ...Object.fromEntries(ran.map((name) => [name, "SUCCESS"])), ...conclusions };
  const nodes = Object.entries(results).map(([name, conclusion]) => ({ name, conclusion }));
  return {
    createdAt: new Date(NOW - age).toISOString(), workflowRun: { databaseId: id, event, file, workflow: { name: workflow } },
    checkRuns: { totalCount: nodes.length, nodes }, ready: { nodes: [{ annotations: { nodes: notes } }] }, draft: { nodes: [] },
  };
}
const repositoryOf = (nodes, { base = "main", pulls = [{ number: 7, headRefOid: SHA }] } = {}) => ({
  pullRequest: { headRefOid: SHA, baseRefName: base, timelineItems: { nodes: [] } },
  object: { associatedPullRequests: { totalCount: pulls.length, nodes: pulls }, checkSuites: { totalCount: nodes.length, nodes } },
});
const left = (kind, nodes, scope, options) =>
  remaining(kind, { scope, runs: earlierRuns({ ...WORKFLOWS[kind], repository: repositoryOf(nodes, options), sha: SHA, number: 7, defaultBranch: "main", runId: 99, now: NOW }) });
const evaluate = (expression, context) => new Function(...Object.keys(context), `return ${String(expression).replace(/^\$\{\{|\}\}$/g, "")}`)(...Object.values(context));

test("land runs only the Kani jobs that didn't already pass before it", () => {
  assert.ok(BLOCKING.length > 0 && BLOCKING.length < ALL.length);
  const names = new Set(BLOCKING.map((job) => job.name));
  assert.deepEqual(left("kani", [suite("kani", 10, { matrix: BLOCKING, only: "" })], KANI), ALL.filter((job) => !names.has(job.name)));
  assert.deepEqual(left("kani", [suite("kani", 10, KANI)], KANI), []);
  assert.deepEqual(left("kani", [], KANI), ALL);
});

test("land still starts every fixture shard the first time, and none that a full or scoped run on the commit already passed", () => {
  assert.deepEqual(left("fixtures", [suite("fixtures", 10, WAITING)], FULL), FULL.matrix, "Tier 3 held the shards back, so land is their first run");
  assert.deepEqual(left("fixtures", [suite("fixtures", 10, FULL)], FULL), [], "land after full-ci");
  assert.deepEqual(left("fixtures", [suite("fixtures", 10, ONE)], ONE), [], "land after a scoped run");
  assert.deepEqual(left("fixtures", [suite("fixtures", 10, ONE)], FULL), FULL.matrix, "full-ci widens a scoped run whose shard has the same name");
  assert.deepEqual(left("fixtures", [suite("fixtures", 10, ONE)], { ...ONE, only: "engine/ardiacore-linux/tests/test_live.py" }), [1]);
});

test("a job that failed, was cancelled, was skipped or still runs is never reused, and one bad fixture shard reruns all five", () => {
  for (const conclusion of ["FAILURE", "CANCELLED", "TIMED_OUT", "SKIPPED", "NEUTRAL", "STARTUP_FAILURE", null]) {
    const [job] = ALL;
    assert.deepEqual(left("kani", [suite("kani", 10, KANI, { [`Kani (${job.name})`]: conclusion })], KANI), [job], String(conclusion));
    assert.deepEqual(left("fixtures", [suite("fixtures", 10, FULL, { "Linux engine fixtures (3)": conclusion })], FULL), FULL.matrix, String(conclusion));
  }
  const failed = { "Linux engine fixtures (1)": "FAILURE" };
  assert.deepEqual(left("fixtures", [suite("fixtures", 10, FULL), suite("fixtures", 20, FULL, failed)], FULL), FULL.matrix, "the newest run decides");
  assert.deepEqual(left("fixtures", [suite("fixtures", 10, FULL, failed), suite("fixtures", 20, FULL)], FULL), []);
  assert.deepEqual(left("fixtures", [suite("fixtures", 10, FULL), suite("fixtures", 20, WAITING)], FULL), [], "a run that skipped the shards doesn't hide the green one");
});

test("a job reruns when its suites changed or its recorded scope can't be read", () => {
  const widened = ALL.map((job, at) => (at ? job : { ...job, suites: `${job.suites} new-suite` }));
  assert.deepEqual(left("kani", [suite("kani", 10, KANI)], { matrix: widened, only: "" }), [widened[0]]);
  for (const [kind, scope] of [["kani", KANI], ["fixtures", FULL]]) {
    const note = noted(kind, scope)[1];
    for (const notes of [[], [note, note], [{ ...note, title: "Other" }], [{ ...note, message: "none" }]]) assert.deepEqual(left(kind, [suite(kind, 10, scope, {}, { notes })], scope), scope.matrix);
    assert.ok(record(kind, scope).length < 4096, "the runner cuts longer notices");
    assert.match(record(kind, WAITING), /::none$/, "an empty notice wouldn't be stored");
    for (const [why, nodes, options] of [
      ["over a day old", [suite(kind, 10, scope, {}, { age: MAX_AGE_MS + 1 })]],
      ["another event", [suite(kind, 10, scope, {}, { event: "push" })]],
      ["another workflow", [suite(kind, 10, scope, {}, { workflow: "GPUI" })]],
      ["another file with this name", [suite(kind, 10, scope), suite(kind, 20, scope, {}, { file: { path: ".github/workflows/gpui.yml" } })]],
      ["an unknown file", [suite(kind, 10, scope), suite(kind, 20, scope, {}, { file: null })]],
      ["this run", [suite(kind, 99, scope)]],
      ["a stacked base", [suite(kind, 10, scope)], { base: "stack/a" }],
      ["a second pull request", [suite(kind, 10, scope)], { pulls: [{ number: 7, headRefOid: SHA }, { number: 8, headRefOid: SHA }] }],
    ]) assert.deepEqual(left(kind, nodes, scope, options), scope.matrix, `${kind}: ${why}`);
  }
});

test("both workflows record every pull request run, look up only on a label's first attempt, and feed the result to the matrix", () => {
  for (const [kind, [file, planner, runner, output]] of Object.entries(FILES)) {
    const { jobs, name } = docs[kind];
    const { workflow, scopeJob } = WORKFLOWS[kind];
    assert.deepEqual([name, jobs[planner].name], [workflow, scopeJob], file);
    assert.equal(jobs[planner].permissions.checks, "read");
    const steps = jobs[planner].steps;
    const lookup = steps.find((step) => step.id === "reuse");
    const recorder = steps.find((step) => step.run === `node default-branch/scripts/ci/matrix-reuse.mjs ${kind} --record`);
    assert.equal(lookup.run, `node default-branch/scripts/ci/matrix-reuse.mjs ${kind}`);
    assert.equal(recorder.if, "github.event_name == 'pull_request'");
    assert.deepEqual([lookup["continue-on-error"], recorder["continue-on-error"]], [true, true]);
    assert.deepEqual([recorder.env.MATRIX, recorder.env.ONLY], [lookup.env.MATRIX, lookup.env.ONLY]);
    const looksUp = (event_name, action, run_attempt = 1) => evaluate(lookup.if, { github: { event_name, run_attempt, event: { action } } });
    assert.deepEqual([looksUp("pull_request", "labeled"), looksUp("pull_request", "labeled", 2), looksUp("pull_request", "synchronize"), looksUp("push"), looksUp("workflow_dispatch")], [true, false, false, false, false]);
    const planned = lookup.env.MATRIX.match(/steps\.(\w+)\.outputs\.(\w+)/);
    const outputOf = (matrix) => evaluate(jobs[planner].outputs[output], { steps: { reuse: { outputs: matrix ? { matrix } : {} }, [planned[1]]: { outputs: { [planned[2]]: "[1]" } } } });
    assert.deepEqual([outputOf(), outputOf("[]"), outputOf("[2]")], ["[1]", "[]", "[2]"]);
    const starts = (value) => evaluate(jobs[runner].if, { cancelled: () => false, needs: { gate: { result: "skipped", outputs: {} }, [planner]: { result: "success", outputs: { [output]: value } } } });
    assert.deepEqual([starts("[]"), starts("[1]")], [false, true]);
    const checkouts = steps.filter((step) => step.uses?.startsWith("actions/checkout@") && evaluate(step.if ?? "true", { github: { event_name: "pull_request" } }));
    const [own, pinned] = checkouts;
    assert.equal(checkouts.length, 2, file);
    assert.deepEqual([own.with.ref, own.with.path, own.with["fetch-depth"]], [undefined, undefined, 2], "planning compares the merge commit with its first parent");
    assert.deepEqual([pinned.with.ref, pinned.with.path, pinned.if], ["${{ github.event.repository.default_branch }}", "default-branch", "github.event_name == 'pull_request'"]);
    assert.deepEqual(pinned.with["sparse-checkout"].trim().split("\n"), ["/scripts/ci/check-reuse.mjs", "/scripts/ci/matrix-reuse.mjs"]);
    assert.equal(pinned["continue-on-error"], true, "a failed checkout costs the lookup, not the run");
    assert.ok(steps.indexOf(pinned) > steps.findIndex((step) => step.id === planned[1]) && steps.indexOf(pinned) < steps.indexOf(recorder));
    assert.ok(queryFor(scopeJob).includes(`checkName: "${scopeJob}"`));
  }
  assert.equal(docs.kani.jobs.prove.name, "Kani (${{ matrix.job.name }})");
  assert.equal(docs.fixtures.jobs.checks.name, "Linux engine fixtures");
});

test("the Land gate passes on a run that reused every job and fails on one whose new job failed", () => {
  for (const [kind, scope] of [["kani", KANI], ["fixtures", FULL]]) {
    const { workflow, scopeJob } = WORKFLOWS[kind];
    const check = (id, suiteId, name, conclusion, from = workflow) => ({ kind: "check", id, suiteId, app: "github-actions", workflow: from, event: "pull_request", name, status: "COMPLETED", conclusion });
    const suiteOf = (id, conclusion, from = workflow) => ({ id, app: "github-actions", workflow: from, event: "pull_request", hasRun: true, status: "COMPLETED", conclusion });
    const names = checksOf(kind, scope);
    const judge = (name, conclusion, whole) => gate.evaluate({
      labels: ["vouch:trusted", gate.LAND], issue: { state: "linked", numbers: [1] }, visual: { state: "unneeded" }, uiSurface: { state: "unneeded" },
      codex: { head: "a", complete: true, review: { commit_sha: "a", status: "completed", has_any_findings: false } },
      contexts: [
        check(1, 1, "conventions", "SUCCESS", gate.ANCHOR_WORKFLOW), ...names.map((one, at) => check(100 + at, 10, one, "SUCCESS")),
        check(200, 20, scopeJob, "SUCCESS"), check(201, 20, name, conclusion),
      ],
      suites: [suiteOf(1, "SUCCESS", gate.ANCHOR_WORKFLOW), suiteOf(10, "SUCCESS"), suiteOf(20, whole)],
    });
    assert.deepEqual(judge(docs[kind].jobs[FILES[kind][2]].name, "SKIPPED", "SUCCESS"), { state: "success", reasons: [] }, kind);
    assert.equal(judge(names[0], "FAILURE", "FAILURE").state, "failure", kind);
  }
});

test("vouch doesn't start a fork's run again because it reused every job, but still starts one its gate held", async () => {
  for (const [kind, [file, , runner]] of Object.entries(FILES)) {
    const skipped = { name: docs[kind].jobs[runner].name, conclusion: "skipped" };
    const reran = async (planned) => {
      const started = [];
      const repo = { full_name: "someone/ardia" };
      const actions = {
        listWorkflowRuns: async ({ workflow_id }) => ({ data: { workflow_runs: workflow_id === file ? [{ id: 20, status: "completed", conclusion: "success", head_branch: "topic", head_repository: repo }] : [] } }),
        listJobsForWorkflowRun: async () => ({ data: [{ name: "gate", conclusion: "success" }, { name: WORKFLOWS[kind].scopeJob, conclusion: planned }, skipped] }),
        reRunWorkflow: async ({ run_id }) => started.push(run_id),
      };
      await vouch.run({
        github: { rest: { actions }, paginate: async (method, params) => (await method(params)).data },
        context: { eventName: "pull_request_target", repo: { owner: "o", repo: "r" }, payload: { action: "labeled", label: { name: vouch.RUN_CI }, repository: { default_branch: "main" }, pull_request: { number: 7, state: "open", head: { sha: SHA, ref: "topic", repo } } } },
        core: { info() {}, warning: assert.fail }, pace: async () => {}, settle: async () => {},
      });
      return started;
    };
    assert.deepEqual([await reran("success"), await reran("skipped")], [[], [20]], file);
  }
});

test("the script asks GitHub once, records without asking, and runs everything when the answer is unreadable", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "matrix-reuse-test-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  writeFileSync(join(dir, "gh"), '#!/bin/bash\necho "$1 $2" >>"$DIR/calls"\ncat "$DIR/answer"\nexit "$STATUS"\n', { mode: 0o755 });
  const run = (kind, scope, body, { status = 0, mode = [] } = {}) => {
    writeFileSync(join(dir, "answer"), body);
    for (const name of ["calls", "output"]) writeFileSync(join(dir, name), "");
    const result = spawnSync(process.execPath, [join(REPO, "scripts/ci/matrix-reuse.mjs"), kind, ...mode], {
      encoding: "utf8",
      env: {
        PATH: `${dir}:${process.env.PATH}`, DIR: dir, STATUS: String(status), GITHUB_REPOSITORY: "o/r", GITHUB_RUN_ID: "99", GITHUB_OUTPUT: join(dir, "output"),
        PR: "7", HEAD_SHA: SHA, DEFAULT_BRANCH: "main", MATRIX: JSON.stringify(scope.matrix), ONLY: scope.only,
      },
    });
    assert.equal(result.status, 0, result.stderr);
    return { stdout: result.stdout, calls: readFileSync(join(dir, "calls"), "utf8"), output: readFileSync(join(dir, "output"), "utf8") };
  };
  const answer = (kind, scope, options) => JSON.stringify({ data: { repository: repositoryOf([{ ...suite(kind, 10, scope, {}, options), createdAt: new Date().toISOString() }]) } });
  for (const [kind, scope] of [["kani", KANI], ["fixtures", FULL]]) {
    assert.deepEqual(run(kind, scope, "", { mode: ["--record"] }), { stdout: `${record(kind, scope)}\n`, calls: "", output: "" });
    const found = run(kind, scope, answer(kind, scope));
    assert.deepEqual([found.calls, found.output], ["api graphql\n", "matrix=[]\n"]);
    assert.equal(run(kind, scope, answer(kind, WAITING)).output, "");
    assert.equal(run(kind, scope, answer(kind, scope, { file: { path: ".github/workflows/gpui.yml" } })).output, "", "the script checks the workflow file too");
    for (const [body, status] of [["", 1], ["not json", 0], [JSON.stringify({ data: { repository: { pullRequest: null, object: null } } }), 0]]) {
      const failed = run(kind, scope, body, { status });
      assert.equal(failed.output, "");
      assert.match(failed.stdout, /^::warning::Could not record or look up job scopes/);
    }
  }
  assert.equal(run("fixtures", WAITING, "").calls, "", "nothing planned, nothing to ask");
});
