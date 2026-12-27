import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";
import { earlierRuns, fingerprints, JOBS, MAX_AGE_MS, QUERY, record, reuse } from "./gpui-reuse.mjs";

const YAML = requirePackage("yaml");
const REPO = fileURLToPath(new URL("../../", import.meta.url));
const { jobs } = YAML.parse(readFileSync(join(REPO, ".github/workflows/gpui.yml"), "utf8"));
const gate = createRequire(import.meta.url)("../../.github/land/gate.cjs");
const IDS = {
  planner_tests: ["planner-tests"], lint: ["lint"], linux: ["linux", "linux-test", "linux-shards"], engine_smoke: ["engine-smoke"], macos: ["macos"],
  macos_lint: ["macos-lint"], bundle: ["bundle"], windows_lint: ["windows-lint"], windows: ["windows-build"],
};
const HEAVY = Object.values(IDS).flat().filter((id) => id !== "linux-test");
const NOW = Date.parse("2026-12-26T12:00:00Z");
const SHA = "a".repeat(40);
const ALL = Object.values(JOBS).flatMap(({ checks }) => checks);

const SCOPE = {
  ...Object.fromEntries(Object.values(JOBS).flatMap(({ reads }) => reads).map((name) => [name, name.startsWith("run_") ? "true" : "ardia-ui"])),
  full: "false", linux_shards: "[1,2]", planner_tests_full: "false", windows_tests: "focused", windows_refresh: "false",
};

const noted = (scope) => {
  const [, title, message] = record(scope).match(/^::notice title=([^:]+)::(.*)$/);
  return [{ title: "", message: "GPUI macOS and Windows tests skip a draft pull request." }, { title, message }];
};
const suite = (id, conclusions = {}, { draft = false, scope = SCOPE, notes = noted(scope), age = 60_000, workflow = "GPUI", file = { path: ".github/workflows/gpui.yml" }, event = "pull_request", total } = {}) => {
  const results = { [`GPUI test scope${draft ? " (draft)" : ""}`]: "SUCCESS", ...Object.fromEntries(ALL.map((name) => [name, "SUCCESS"])), "GPUI crates": "SUCCESS", ...conclusions };
  const nodes = Object.entries(results).map(([name, conclusion]) => ({ name, conclusion }));
  return {
    createdAt: new Date(NOW - age).toISOString(),
    workflowRun: { databaseId: id, event, file, workflow: { name: workflow } },
    checkRuns: { totalCount: total ?? nodes.length, nodes },
    ready: { nodes: draft ? [] : [{ annotations: { nodes: notes } }] },
    draft: { nodes: draft ? [{ annotations: { nodes: notes } }] : [] },
  };
};
const BUNDLE_SKIPPED = { "GPUI macOS bundle": "SKIPPED" };
const DRAFT_SKIPPED = { ...BUNDLE_SKIPPED, "GPUI macOS (native)": "SKIPPED", "GPUI lint (macOS)": "SKIPPED", "GPUI Windows (x64)": "SKIPPED" };

const repositoryOf = (suites, { base = "main", changes = [], pulls = [{ number: 7, headRefOid: SHA }], head = SHA, totalSuites } = {}) => ({
  pullRequest: { headRefOid: head, baseRefName: base, timelineItems: { nodes: changes.map((createdAt) => ({ createdAt })) } },
  object: { associatedPullRequests: { totalCount: pulls.length, nodes: pulls }, checkSuites: { totalCount: totalSuites ?? suites.length, nodes: suites } },
});
const runsOf = (suites, options) => earlierRuns({ repository: repositoryOf(suites, options), sha: SHA, number: 7, defaultBranch: "main", runId: 99, now: NOW });
const decide = (suites, { scope = SCOPE, ...options } = {}) => reuse({ runs: runsOf(suites, options), scope });

function evaluate(expression, context) {
  return new Function(...Object.keys(context), `return ${String(expression).replace(/^\$\{\{|\}\}$/g, "")}`)(...Object.values(context));
}

function started(outputs, scope = SCOPE) {
  const plan = { result: "success", outputs: { ...scope, ...outputs } };
  const context = { cancelled: () => false, always: () => true, github: { event_name: "pull_request" }, needs: { plan } };
  return HEAVY.filter((id) => evaluate(jobs[id].if, context));
}

test("a land label on a commit where every planned job passed starts no job", () => {
  const outputs = decide([suite(10)]);
  assert.deepEqual(started(outputs), []);
  assert.equal(outputs.reports_verified, "true", "the earlier GPUI crates already compared the Mac and Linux reports");
  assert.deepEqual(started({}), HEAVY, "without a lookup every planned job runs");
});

test("land on a ready pull request runs only the bundle it unlocks", () => {
  assert.deepEqual(started(decide([suite(10, BUNDLE_SKIPPED)])), ["bundle"]);
});

test("land on a draft runs the Mac and Windows jobs the draft skipped and keeps green Linux jobs", () => {
  const outputs = decide([suite(10, DRAFT_SKIPPED, { draft: true })]);
  assert.deepEqual(started(outputs), ["macos", "macos-lint", "bundle", "windows-build"]);
  assert.equal(outputs.linux_reports_run, "10", "the Mac report is still compared with the earlier Linux reports");
  assert.equal(outputs.macos_reports_run, undefined);
  assert.equal(outputs.reports_verified, undefined);
});

test("a job that failed, was cancelled, timed out, was skipped or still runs is never reused", () => {
  for (const conclusion of ["FAILURE", "CANCELLED", "TIMED_OUT", "SKIPPED", "NEUTRAL", "STARTUP_FAILURE", null]) {
    for (const [job, { checks }] of Object.entries(JOBS)) {
      for (const name of checks) {
        const outputs = decide([suite(10, { [name]: conclusion, "GPUI crates": "FAILURE" })]);
        assert.equal(outputs[`reuse_${job}`], undefined, `${name} ${conclusion}`);
        assert.deepEqual(started(outputs), IDS[job].filter((id) => HEAVY.includes(id)), `${name} ${conclusion} reruns its own jobs only`);
      }
    }
  }
});

test("one Linux shard that didn't pass reruns the build and every shard", () => {
  const outputs = decide([suite(10, { "GPUI Linux shards": "FAILURE", "GPUI crates": "FAILURE" })]);
  assert.deepEqual(started(outputs), ["linux", "linux-shards"]);
  assert.equal(outputs.macos_reports_run, "10", "new Linux reports are compared with the earlier Mac report");
  const shard = (build) => evaluate(jobs["linux-test"].if, { cancelled: () => false, needs: { linux: { result: build } } });
  assert.deepEqual([shard("skipped"), shard("success")], [false, true], "shards follow the build");
});

test("the newest run that didn't skip a job decides, so a green job skipped by an earlier label stays reusable", () => {
  const skippedAll = Object.fromEntries(ALL.map((name) => [name, "SKIPPED"]));
  assert.deepEqual(started(decide([suite(10), suite(20, skippedAll)])), []);
  assert.deepEqual(started(decide([suite(10), suite(20, { ...skippedAll, "GPUI lint (Linux)": "FAILURE" })])), ["lint"]);
  assert.deepEqual(started(decide([suite(20), suite(10, { "GPUI lint (Linux)": "FAILURE" })])), [], "an older failure that passed since doesn't count");
});

test("reports are compared again unless one green run already compared both", () => {
  const failed = decide([suite(10, { "GPUI crates": "FAILURE" })]);
  assert.equal(failed.reports_verified, undefined);
  assert.deepEqual([failed.linux_reports_run, failed.macos_reports_run], ["10", "10"]);
  const split = decide([suite(10, { "GPUI macOS (native)": "SKIPPED" }), suite(20, { "GPUI Linux (x64) build": "SKIPPED", "GPUI Linux shards": "SKIPPED" })]);
  assert.deepEqual([split.reports_verified, split.linux_reports_run, split.macos_reports_run], [undefined, "10", "20"]);
  const macScope = { ...SCOPE, run_linux_portable: "false" };
  const macOnly = decide([suite(10, {}, { scope: macScope })], { scope: macScope });
  assert.deepEqual([macOnly.reports_verified, macOnly.linux_reports_run], ["true", undefined]);
  const noMacScope = { ...SCOPE, run_macos: "false" };
  const noMac = decide([suite(10, { "GPUI crates": "FAILURE" }, { scope: noMacScope })], { scope: noMacScope });
  assert.deepEqual([noMac.reports_verified, noMac.linux_reports_run, noMac.macos_reports_run], [undefined, undefined, undefined]);
});

const FULL = { ...SCOPE, full: "true", planner_tests_full: "true", linux_crates_csv: "ardia-app,ardia-ui" };

test("a job reruns when main added a crate that widens what it covers", () => {
  const widened = { ...SCOPE, linux_crates_csv: "ardia-new,ardia-ui" };
  const outputs = decide([suite(10)], { scope: widened });
  assert.deepEqual(started(outputs, widened), ["linux", "linux-shards"], "the earlier Linux run never built ardia-new");
  assert.equal(outputs.macos_reports_run, "10");
  for (const [job, { reads }] of Object.entries(JOBS)) {
    for (const name of reads) assert.equal(decide([suite(10)], { scope: { ...SCOPE, [name]: "changed" } })[`reuse_${job}`], undefined, `${job} ${name}`);
  }
});

test("land after a green full-ci run reuses it, and full-ci after a narrower run reruns what it widens", () => {
  assert.deepEqual(started(decide([suite(10, {}, { scope: FULL })], { scope: FULL }), FULL), []);
  const widened = decide([suite(10)], { scope: FULL });
  assert.deepEqual(started(widened, FULL), HEAVY.filter((id) => id !== "bundle" && id !== "engine-smoke"));
  assert.equal(widened.reuse_bundle, "true", "a job full-ci doesn't widen is still reused");
  const narrower = { ...SCOPE, windows_lint_crates_csv: "less" };
  assert.ok(started(decide([suite(10, DRAFT_SKIPPED, { draft: true, scope: narrower })])).includes("windows-lint"));
});

test("a run whose scope can't be read is never reused", () => {
  const [draftNote, note] = noted(SCOPE);
  for (const [why, notes] of [
    ["no notice", []],
    ["only another notice", [draftNote]],
    ["two records", [note, note]],
    ["an empty record", [{ ...note, message: "" }]],
    ["a cut-off record", [{ ...note, message: note.message.slice(0, 20) }]],
    ["another title", [{ ...note, title: "Other" }]],
  ]) assert.deepEqual(started(decide([suite(10, {}, { notes })])), HEAVY, why);
  const { linux_crates_csv: _, ...unplanned } = SCOPE;
  assert.equal(fingerprints(unplanned).linux, undefined);
  assert.equal(decide([suite(10, {}, { scope: unplanned })], { scope: unplanned }).reuse_linux, undefined, "two unknown scopes don't match");
  assert.ok(record(SCOPE).length < 4096, "the runner cuts longer notices");
});

test("a run counts only for this pull request's commit, base and last day", () => {
  assert.equal(runsOf([suite(10)]).length, 1);
  for (const [why, suites, options] of [
    ["another workflow", [suite(10, {}, { workflow: "Windows" })]],
    ["a push", [suite(10, {}, { event: "push" })]],
    ["this run", [suite(99)]],
    ["over a day old", [suite(10, {}, { age: MAX_AGE_MS + 1 })]],
    ["a stacked base", [suite(10)], { base: "stack/a" }],
    ["a base changed since", [suite(10)], { changes: [new Date(NOW - 30_000).toISOString()] }],
    ["a newer head", [suite(10)], { head: "b".repeat(40) }],
    ["a second pull request on the commit", [suite(10)], { pulls: [{ number: 7, headRefOid: SHA }, { number: 8, headRefOid: SHA }] }],
    ["suites that weren't all read", [suite(10)], { totalSuites: 101 }],
    ["checks that weren't all read", [suite(10, {}, { total: 41 })]],
  ]) assert.deepEqual(runsOf(suites, options), [], why);
  assert.equal(runsOf([suite(10)], { changes: [new Date(NOW - 90_000).toISOString()] }).length, 1, "a base changed before the run");
});

test("a run named GPUI from another workflow file, or from an unknown one, reuses nothing", () => {
  for (const file of [{ path: ".github/workflows/kani.yml" }, { path: "" }, {}, null]) {
    const posing = suite(20, {}, { file });
    assert.deepEqual(runsOf([posing]), [], JSON.stringify(file));
    assert.deepEqual(runsOf([suite(10), posing]), [], `${JSON.stringify(file)} after a real run`);
  }
  const other = suite(20, {}, { workflow: "Kani", file: { path: ".github/workflows/kani.yml" } });
  assert.deepEqual(runsOf([suite(10), other]).map((run) => run.id), [10], "a workflow with its own name changes nothing");
});

test("the lookup runs only for a label's first attempt, and never for a push or a new commit", () => {
  const step = jobs.plan.steps.find((item) => item.id === "reuse");
  const runs = (event_name, action, run_attempt = 1) => evaluate(step.if, { github: { event_name, run_attempt, event: { action } } });
  assert.equal(runs("pull_request", "labeled"), true);
  assert.equal(runs("pull_request", "labeled", 2), false, "Re-run all jobs runs everything");
  for (const action of ["opened", "synchronize", "reopened", "ready_for_review"]) assert.equal(runs("pull_request", action), false, action);
  assert.equal(runs("push"), false);
  assert.equal(step["continue-on-error"], true);
  const recorder = jobs.plan.steps.find((item) => item.run === "node default-branch/scripts/ci/gpui-reuse.mjs --record");
  assert.equal(recorder.if, "github.event_name == 'pull_request'", "every pull request run records its scopes, so a later label can compare them");
  assert.equal(recorder["continue-on-error"], true);
  assert.equal(recorder.env.SCOPE, step.env.SCOPE);
  assert.match(QUERY, new RegExp(`checkName: "${jobs.plan.name.split("$")[0]}"`));
  assert.equal(jobs.plan.permissions.checks, "read");
  assert.ok(jobs.plan.steps.findIndex((item) => item.id === "scope") < jobs.plan.steps.indexOf(step));
  assert.equal(step.run, "node default-branch/scripts/ci/gpui-reuse.mjs");
  const checkouts = jobs.plan.steps.filter((item) => item.uses?.startsWith("actions/checkout@"));
  const [own, pinned] = checkouts;
  assert.equal(checkouts.length, 2);
  assert.deepEqual([own.with.ref, own.with.path, own.if], [undefined, undefined, undefined], "planning reads this run's own commit");
  assert.doesNotMatch(own.with["sparse-checkout"], /reuse/);
  assert.deepEqual([pinned.with.ref, pinned.with.path, pinned.if], ["${{ github.event.repository.default_branch }}", "default-branch", "github.event_name == 'pull_request'"]);
  assert.deepEqual(pinned.with["sparse-checkout"].trim().split("\n"), ["/scripts/ci/check-reuse.mjs", "/scripts/ci/gpui-reuse.mjs"]);
  assert.equal(pinned["continue-on-error"], true, "a failed checkout costs the lookup, not the run");
  assert.ok(jobs.plan.steps.indexOf(pinned) > jobs.plan.steps.findIndex((item) => item.id === "scope") && jobs.plan.steps.indexOf(pinned) < jobs.plan.steps.indexOf(recorder));
});

const namesOf = ({ name, strategy }) => strategy?.matrix.include?.map((entry) => name.replace("${{ matrix.os }}", entry.os)) ?? [name];

test("every plan output a job reads decides whether it can be reused", () => {
  for (const [job, ids] of Object.entries(IDS)) {
    const { if: _, ...first } = jobs[ids[0]];
    const text = JSON.stringify([jobs[ids[0]].if, first, ...ids.slice(1).map((id) => jobs[id])]);
    const read = new Set([...text.matchAll(/needs\.plan\.outputs\.(\w+)/g)].map(([, name]) => name));
    assert.ok(read.delete(`reuse_${job}`), `${job} skips when it can be reused`);
    assert.deepEqual([...read].sort(), [...JOBS[job].reads].sort(), job);
    assert.deepEqual(JOBS[job].checks, ids.filter((id) => id !== "linux-test").flatMap((id) => namesOf(jobs[id])), job);
  }
  const outputs = [...Object.keys(JOBS).map((job) => `reuse_${job}`), "reports_verified", "linux_reports_run", "macos_reports_run"];
  for (const name of outputs) assert.equal(jobs.plan.outputs[name], `\${{ steps.reuse.outputs.${name} }}`);
});

const verdict = jobs.coverage.steps[0];
function crates(outputs, results = {}) {
  const ran = new Set(started(outputs));
  const needs = { plan: { outputs: { ...SCOPE, ...outputs } } };
  for (const id of HEAVY) needs[id] = { result: results[id] ?? (ran.has(id) ? "success" : "skipped") };
  const env = Object.fromEntries(Object.entries(verdict.env).map(([key, value]) => [key, String(evaluate(value.replace(/needs\.([\w]+-[\w-]+)/g, 'needs["$1"]'), { needs }) ?? "")]));
  return spawnSync("bash", ["-c", verdict.run], { encoding: "utf8", env: { PATH: process.env.PATH, ...env } });
}

test("GPUI crates accepts a skipped job only when it was reused", () => {
  for (const suites of [[suite(10)], [suite(10, BUNDLE_SKIPPED)], [suite(10, DRAFT_SKIPPED, { draft: true })]]) {
    const result = crates(decide(suites));
    assert.equal(result.status, 0, result.stdout + result.stderr);
    assert.match(result.stdout, /::notice::GPUI Linux shards already passed on this commit/);
  }
  assert.equal(crates({}, { lint: "skipped" }).status, 1);
  const outputs = decide([suite(10, BUNDLE_SKIPPED)]);
  for (const result of ["failure", "cancelled", "skipped"]) assert.equal(crates(outputs, { bundle: result }).status, 1, result);
  assert.equal(crates(outputs, { lint: "failure" }).status, 1, "a reused job that ran and failed anyway still fails");
});

test("GPUI crates reads each report from the run that made it", () => {
  const steps = jobs.coverage.steps.slice(1);
  const active = (outputs) => steps.filter((step) => evaluate(step.if, { needs: { plan: { outputs: { linux_reports_run: "", macos_reports_run: "", ...SCOPE, ...outputs } } } }));
  assert.deepEqual(active(decide([suite(10)])), [], "nothing is downloaded when an earlier run compared the reports");
  const sources = active(decide([suite(10, DRAFT_SKIPPED, { draft: true })])).filter((step) => step.uses?.startsWith("actions/download-artifact@")).map((step) => [step.with.pattern, step.with["run-id"]]);
  assert.deepEqual(sources, [["gpui-report-*", undefined], ["gpui-report-linux-*", "${{ needs.plan.outputs.linux_reports_run }}"]]);
  assert.equal(jobs.coverage.permissions.actions, "read");
});

test("the Land gate passes on a run that reused every job and fails on one whose new job failed", () => {
  const context = (id, suiteId, name, conclusion, workflow = "GPUI") => ({ kind: "check", id, suiteId, app: "github-actions", workflow, event: "pull_request", name, status: "COMPLETED", conclusion });
  const suiteOf = (id, conclusion, workflow = "GPUI") => ({ id, app: "github-actions", workflow, event: "pull_request", hasRun: true, status: "COMPLETED", conclusion });
  const judge = (bundle, conclusion) => gate.evaluate({
    labels: ["vouch:trusted", gate.LAND], issue: { state: "linked", numbers: [1] }, visual: { state: "unneeded" }, uiSurface: { state: "unneeded" },
    codex: { head: "a", complete: true, review: { commit_sha: "a", status: "completed", has_any_findings: false } },
    contexts: [
      context(1, 1, "conventions", "SUCCESS", gate.ANCHOR_WORKFLOW),
      ...ALL.map((name, at) => context(100 + at, 10, name, "SUCCESS")),
      context(200, 20, "GPUI test scope", "SUCCESS"), context(230, 20, "GPUI crates", conclusion),
      ...ALL.map((name, at) => context(201 + at, 20, name, name === "GPUI macOS bundle" ? bundle : "SKIPPED")),
    ],
    suites: [suiteOf(1, "SUCCESS", gate.ANCHOR_WORKFLOW), suiteOf(10, "SUCCESS"), suiteOf(20, conclusion)],
  });
  assert.deepEqual(judge("SKIPPED", "SUCCESS"), { state: "success", reasons: [] });
  assert.equal(judge("SUCCESS", "SUCCESS").state, "success");
  assert.equal(judge("FAILURE", "FAILURE").state, "failure");
});

test("the script asks GitHub once and runs everything when the answer is an error or unreadable", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "gpui-reuse-test-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const recording = spawnSync(process.execPath, [join(REPO, "scripts/ci/gpui-reuse.mjs"), "--record"], { encoding: "utf8", env: { PATH: dir, SCOPE: JSON.stringify(SCOPE) } });
  assert.deepEqual([recording.status, recording.stdout], [0, `${record(SCOPE)}\n`], "recording asks GitHub nothing");
  const run = (body, status = 0) => {
    writeFileSync(join(dir, "answer"), body);
    writeFileSync(join(dir, "gh"), '#!/bin/bash\necho "$1 $2" >>"$DIR/calls"\ncat "$DIR/answer"\nexit "$STATUS"\n', { mode: 0o755 });
    for (const name of ["calls", "output"]) writeFileSync(join(dir, name), "");
    const result = spawnSync(process.execPath, [join(REPO, "scripts/ci/gpui-reuse.mjs")], {
      encoding: "utf8",
      env: {
        PATH: `${dir}:${process.env.PATH}`, DIR: dir, STATUS: String(status), GITHUB_REPOSITORY: "o/r", GITHUB_RUN_ID: "99", GITHUB_OUTPUT: join(dir, "output"),
        PR: "7", HEAD_SHA: SHA, DEFAULT_BRANCH: "main", SCOPE: JSON.stringify(SCOPE),
      },
    });
    assert.equal(result.status, 0, result.stderr);
    assert.equal(readFileSync(join(dir, "calls"), "utf8"), "api graphql\n");
    return { stdout: result.stdout, outputs: Object.fromEntries(readFileSync(join(dir, "output"), "utf8").split("\n").filter(Boolean).map((line) => line.split("="))) };
  };
  const fresh = suite(10, BUNDLE_SKIPPED);
  fresh.createdAt = new Date().toISOString();
  const found = run(JSON.stringify({ data: { repository: repositoryOf([fresh]) } }));
  assert.deepEqual(started(found.outputs), ["bundle"]);
  fresh.workflowRun.file.path = ".github/workflows/kani.yml";
  assert.deepEqual(run(JSON.stringify({ data: { repository: repositoryOf([fresh]) } })).outputs, {}, "the script checks the workflow file too");
  for (const [body, status] of [["", 1], ["not json", 0], [JSON.stringify({ data: { repository: { pullRequest: null, object: null } } }), 0]]) {
    const failed = run(body, status);
    assert.deepEqual(failed.outputs, {});
    assert.match(failed.stdout, /^::warning::Could not record or look up GPUI job scopes/);
    assert.deepEqual(started(failed.outputs), HEAVY);
  }
  assert.doesNotMatch(QUERY, /mutation/);
});
