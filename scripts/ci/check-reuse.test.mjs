import assert from "node:assert/strict";
import test from "node:test";
import { earlierRuns, jobFingerprints, newest, notice, orRunEverything, passed } from "./check-reuse.mjs";

const NOW = Date.parse("2026-12-26T12:00:00Z");
const connection = (nodes) => ({ totalCount: nodes.length, nodes });
const note = { title: "Scopes", message: "a=1 b=2" };
const suite = (id, { run = { databaseId: id, event: "pull_request", workflow: { name: "W" } }, checks = [{ name: "a", conclusion: "SUCCESS" }], ready = [note], draft = [] } = {}) => ({
  createdAt: new Date(NOW - 1000).toISOString(), workflowRun: run, checkRuns: connection(checks),
  ready: { nodes: [{ annotations: { nodes: ready } }] }, draft: { nodes: [{ annotations: { nodes: draft } }] },
});
const runsFrom = (workflowPath, ...suites) => earlierRuns({
  repository: { pullRequest: { headRefOid: "s", baseRefName: "main", timelineItems: { nodes: [] } }, object: { associatedPullRequests: connection([{ number: 7, headRefOid: "s" }]), checkSuites: connection(suites) } },
  sha: "s", number: 7, defaultBranch: "main", runId: 99, now: NOW, workflow: "W", workflowPath, title: "Scopes",
});
const runs = (...suites) => runsFrom(undefined, ...suites);

test("runs come newest first, and a suite or check GitHub left out of its answer drops them all", () => {
  assert.deepEqual(runs(suite(1), suite(3), suite(2)).map((run) => run.id), [3, 2, 1]);
  assert.deepEqual(runs(suite(1), suite(2, { run: null })).map((run) => run.id), [1], "a suite without a workflow run");
  assert.deepEqual(runs(suite(1), null), []);
  assert.deepEqual(runs(suite(1), suite(2, { checks: [null] })), []);
});

test("a workflow path, when asked for, has to match on every run with that name", () => {
  const from = (id, file, name = "W") => suite(id, { run: { databaseId: id, event: "pull_request", file, workflow: { name } } });
  const [real, posing, unknown] = [from(1, { path: "w.yml" }), from(2, { path: "x.yml" }), from(3, null)];
  assert.deepEqual(runsFrom("w.yml", real, from(4, { path: "x.yml" }, "X")).map((run) => run.id), [1]);
  for (const other of [posing, unknown]) assert.deepEqual(runsFrom("w.yml", real, other), []);
  assert.deepEqual(runs(real, posing, unknown).map((run) => run.id), [3, 2, 1], "nothing changes for a caller that doesn't ask");
});

test("a scope is read from a ready or a draft notice, never from both", () => {
  const scopes = (options) => runs(suite(1, options))[0].scopes;
  assert.deepEqual([scopes(), scopes({ ready: [], draft: [note] }), scopes({ draft: [note] })], [{ a: "1", b: "2" }, { a: "1", b: "2" }, {}]);
});

test("a skipped job looks further back, and a repeated check passes only when every copy did", () => {
  const [older, newer] = [["SUCCESS"], ["SKIPPED"]].map((all) => ({ checks: all.map((conclusion) => ({ name: "a", conclusion })) }));
  assert.equal(newest([newer, older], (name) => name === "a"), older);
  assert.deepEqual([passed(older, ["a"]), passed(older, ["a", "b"]), passed({ checks: [...older.checks, ...newer.checks] }, ["a"])], [true, false, false]);
});

test("a job with an unknown scope records nothing, and any error only warns", (t) => {
  const jobs = { a: { reads: ["x"] }, b: { reads: ["y"] } };
  assert.deepEqual(Object.keys(jobFingerprints(jobs, { x: "" }, (value) => value !== undefined)), ["a"]);
  assert.deepEqual(jobFingerprints(jobs, { x: "" }, Boolean), {});
  assert.deepEqual([notice("T", [["a", 1], ["b", 2]]), notice("T", []), notice("T", [], "none")], ["::notice title=T::a=1 b=2", "::notice title=T::", "::notice title=T::none"]);
  const log = t.mock.method(console, "log", () => {});
  orRunEverything("T", () => { throw new Error("first\nsecond"); });
  assert.deepEqual(log.mock.calls[0].arguments, ["::warning::Could not record or look up T, so passed jobs run again: first"]);
});
