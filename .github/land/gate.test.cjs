const { requirePackage } = require("../../scripts/lib/packages.cjs");
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const YAML = requirePackage("yaml");
const { PATIENCE_MS } = require("../quota/quota.cjs");
const gate = require("./gate.cjs");

const WORKFLOWS = path.resolve(__dirname, "..", "workflows");
let nextId = 1000;

function run(workflow, name, { app = "github-actions", status = "COMPLETED", conclusion = "SUCCESS", id = (nextId += 1), title = "", suiteId = id, event = workflow ? "pull_request" : "", runId = 0 } = {}) {
  return { kind: "check", id, suiteId, app, workflow, event, runId, name, status, conclusion, title };
}

const conventions = (options = {}) => run("CI", "checks", options);
const greptile = (options = {}) => run("", "Greptile Review", { app: "greptile-apps", ...options });
const coderabbit = (options = {}) => run("", "CodeRabbit", { app: "coderabbitai", title: "Finished", ...options });
const HEAD = "a".repeat(40);
const CODEX_BOT = { __typename: "Bot", login: gate.CODEX_APP };
const CODERABBIT_BOT = { __typename: "Bot", login: gate.CODERABBIT_APP };
const codexState = (head, review = {}) => `<!-- codex-pull-request-review-summary -->\n<!-- codex-review-state:v1 ${JSON.stringify({ code_review: { commit_sha: head, has_any_findings: false, has_unresolved_findings: false, status: "completed", ...review }, security_review: { commit_sha: head, has_any_findings: null, has_unresolved_findings: null, status: "completed" } })} -->\n<details><summary>Codex Review Summary</summary></details>`;
const codexComment = (head, review, author = CODEX_BOT) => ({ author, body: codexState(head, review) });
const codexOf = (comments, head = HEAD, totalCount = comments.length) => gate.codexFacts({ headRefOid: head, comments: { totalCount, nodes: comments } });
const CODEX_PASSED = codexOf([codexComment(HEAD)]);
const crThread = ({ isResolved = false, author = CODERABBIT_BOT, comments } = {}) => ({ isResolved, comments: comments !== undefined ? comments : { nodes: [{ author }] } });
const coderabbitOf = (threads, totalCount = threads.length) => gate.coderabbitFacts({ reviewThreads: { totalCount, nodes: threads } });
const CODERABBIT_CLEAN = coderabbitOf([]);
const LINKED = { state: "linked", numbers: [12] };
const NOT_UI = { state: "unneeded" };
const evalGate = ({ trusted = true, optedIn = true, issue = LINKED, visual = NOT_UI, uiSurface = NOT_UI, codex = null, coderabbit: cr = CODERABBIT_CLEAN, ...options }) => gate.evaluate({ ...options, issue, visual, uiSurface, codex, coderabbit: cr, labels: [...(options.labels || []), ...(trusted ? ["vouch:trusted"] : []), ...(optedIn ? ["land"] : [])] });
const mergeCheck = (options = {}) => run("Merge check", "rule tests on today's main", options);
const green = () => [conventions(), coderabbit(), run("Checks", "repository, vouch and stale tests")];

test("a head whose checks passed, that CodeRabbit reviewed cleanly and nothing holds is ready", () => {
  assert.deepEqual(evalGate({ contexts: green() }), { state: "success", reasons: [] });
  assert.deepEqual(evalGate({ contexts: [conventions(), coderabbit({ conclusion: "NEUTRAL", title: "" })] }), { state: "success", reasons: [] });
  assert.deepEqual(evalGate({ contexts: [conventions(), coderabbit({ conclusion: "SKIPPED", title: "No files to review" })] }), { state: "success", reasons: [] });
});

test("an unauthenticated legacy CodeRabbit commit status can never satisfy the AI review requirement", () => {
  for (const state of ["SUCCESS", "PENDING", "FAILURE", "ERROR"]) {
    const verdict = evalGate({ contexts: [conventions(), { kind: "status", name: "CodeRabbit", state }] });
    assert.equal(verdict.state, "pending", state);
    assert.ok(verdict.reasons.some((reason) => reason.startsWith(gate.CODERABBIT_UNFINISHED)), state);
  }
});

test("an already-completed clean Codex review on the head still lands it while CodeRabbit is missing, running, failed or has threads, and Greptile is advisory", () => {
  const advisory = [
    coderabbit({ status: "QUEUED", conclusion: "", title: "Review queued" }),
    coderabbit({ status: "IN_PROGRESS", conclusion: "", title: "Review in progress" }),
    coderabbit({ conclusion: "FAILURE", title: "Review limit reached" }),
    coderabbit({ conclusion: "ACTION_REQUIRED" }),
    coderabbit({ conclusion: "SKIPPED", title: "Review paused" }),
    greptile({ status: "IN_PROGRESS", conclusion: "" }),
    greptile({ conclusion: "FAILURE" }),
    { kind: "status", name: "CodeRabbit", state: "PENDING" },
    { kind: "status", name: "CodeRabbit", state: "FAILURE" },
  ];
  for (const context of advisory) assert.deepEqual(evalGate({ contexts: [conventions(), context], codex: CODEX_PASSED, coderabbit: coderabbitOf([crThread()]) }), { state: "success", reasons: [] }, JSON.stringify(context));
  assert.deepEqual(evalGate({ contexts: [conventions(), ...advisory], codex: CODEX_PASSED }), { state: "success", reasons: [] });
  assert.deepEqual(evalGate({ contexts: [...green(), greptile({ status: "IN_PROGRESS", conclusion: "" }), greptile({ conclusion: "FAILURE" })] }), { state: "success", reasons: [] });
});

test("a check from an app that isn't a review bot still blocks, even beside a CodeRabbit check", () => {
  assert.equal(evalGate({ contexts: [...green(), run("", "CodeRabbit", { app: "someone-else", conclusion: "FAILURE" })] }).state, "failure");
  assert.equal(evalGate({ contexts: [...green(), run("", "Macroscope", { app: "macroscopeapp", status: "IN_PROGRESS", conclusion: "" })] }).state, "pending");
});

test("a head CodeRabbit hasn't finished reviewing waits while missing, queued, pending or in progress, and passes when waived", () => {
  const cases = {
    missing: [conventions()],
    queued: [conventions(), coderabbit({ status: "QUEUED", conclusion: "", title: "Review queued" })],
    inProgress: [conventions(), coderabbit({ status: "IN_PROGRESS", conclusion: "", title: "Review in progress" })],
    pending: [conventions(), coderabbit({ status: "PENDING", conclusion: "" })],
  };
  for (const [name, contexts] of Object.entries(cases)) {
    const verdict = evalGate({ contexts });
    assert.equal(verdict.state, "pending", name);
    assert.ok(verdict.reasons.some((reason) => reason.startsWith(gate.CODERABBIT_UNFINISHED)), name);
    assert.equal(evalGate({ contexts, labels: [gate.AI_REVIEW_WAIVED] }).state, "success", name);
    assert.equal(evalGate({ contexts, labels: [gate.CODEX_WAIVED] }).state, "success", name);
  }
});

test("CodeRabbit paused, config-skipped, cancelled, failed, rate-limited or with unresolved threads fails with an actionable message until fixed or waived", () => {
  const badChecks = {
    paused: coderabbit({ conclusion: "SKIPPED", title: "Review paused" }),
    autoDisabled: coderabbit({ conclusion: "SKIPPED", title: "Review skipped: automatic reviews are disabled" }),
    excludedLabel: coderabbit({ conclusion: "SKIPPED", title: "Review skipped: excluded by label configuration" }),
    blankSkipped: coderabbit({ conclusion: "SKIPPED", title: "" }),
    neutralPaused: coderabbit({ conclusion: "NEUTRAL", title: "Review paused" }),
    neutralRateLimited: coderabbit({ conclusion: "NEUTRAL", title: "Review rate limited" }),
    neutralHyphenRateLimited: coderabbit({ conclusion: "NEUTRAL", title: "Rate-limited" }),
    neutralLimits: coderabbit({ conclusion: "NEUTRAL", title: "Review limits reached" }),
    cancelled: coderabbit({ conclusion: "CANCELLED", title: "Review cancelled" }),
    rateLimited: coderabbit({ conclusion: "FAILURE", title: "Review limit reached" }),
    timedOut: coderabbit({ conclusion: "TIMED_OUT", title: "" }),
    actionRequired: coderabbit({ conclusion: "ACTION_REQUIRED", title: "" }),
  };
  for (const [name, check] of Object.entries(badChecks)) {
    const verdict = evalGate({ contexts: [conventions(), check] });
    assert.equal(verdict.state, "failure", name);
    assert.match(verdict.reasons.join("\n"), /@coderabbitai review.*ai-review-waived.*codex-waived/, name);
    assert.equal(evalGate({ contexts: [conventions(), check], labels: [gate.AI_REVIEW_WAIVED] }).state, "success", name);
    assert.equal(evalGate({ contexts: [conventions(), check], labels: [gate.CODEX_WAIVED] }).state, "success", name);
  }
  assert.match(evalGate({ contexts: [conventions(), badChecks.paused] }).reasons.join("\n"), /`Review paused`/);
  assert.match(evalGate({ contexts: [conventions(), badChecks.neutralRateLimited] }).reasons.join("\n"), /`Review rate limited`/);
  assert.match(evalGate({ contexts: [conventions(), badChecks.rateLimited] }).reasons.join("\n"), /`Review limit reached`/);
});

test("a newer CodeRabbit check run in the same suite supersedes an older paused or completed run", () => {
  const paused = coderabbit({ id: 100, suiteId: 42, conclusion: "SKIPPED", title: "Review paused" });
  const finished = coderabbit({ id: 200, suiteId: 42, conclusion: "SUCCESS", title: "Finished" });
  const rerun = coderabbit({ id: 300, suiteId: 42, status: "IN_PROGRESS", conclusion: "", title: "Review in progress" });
  assert.equal(evalGate({ contexts: [conventions(), paused, finished] }).state, "success");
  assert.equal(evalGate({ contexts: [conventions(), finished, paused] }).state, "success");
  assert.equal(evalGate({ contexts: [conventions(), finished, rerun] }).state, "pending");
});

test("unresolved CodeRabbit review threads block even when the CodeRabbit check succeeded, while resolved, non-CodeRabbit or impostor threads do not", () => {
  const oneUnresolved = coderabbitOf([crThread({ isResolved: false })]);
  const verdict = evalGate({ contexts: green(), coderabbit: oneUnresolved });
  assert.equal(verdict.state, "failure");
  assert.match(verdict.reasons.join("\n"), /CodeRabbit left 1 unresolved review thread: fix and resolve it, or add `ai-review-waived` \/ `codex-waived`/);
  assert.equal(evalGate({ contexts: green(), coderabbit: oneUnresolved, labels: [gate.AI_REVIEW_WAIVED] }).state, "success");
  assert.equal(evalGate({ contexts: green(), coderabbit: oneUnresolved, labels: [gate.CODEX_WAIVED] }).state, "success");

  const twoUnresolved = coderabbitOf([crThread({ isResolved: false }), crThread({ isResolved: false })]);
  assert.match(evalGate({ contexts: green(), coderabbit: twoUnresolved }).reasons.join("\n"), /CodeRabbit left 2 unresolved review threads: fix and resolve them/);

  const nonBlocking = coderabbitOf([
    crThread({ isResolved: true }),
    crThread({ isResolved: false, author: { __typename: "User", login: "someone" } }),
    crThread({ isResolved: false, author: { __typename: "User", login: gate.CODERABBIT_APP } }),
    crThread({ isResolved: false, author: CODEX_BOT }),
    crThread({ isResolved: false, author: null }),
  ]);
  assert.equal(evalGate({ contexts: green(), coderabbit: nonBlocking }).state, "success");

  assert.equal(evalGate({ contexts: green(), coderabbit: null }).state, "pending");
  assert.equal(evalGate({ contexts: green(), coderabbit: coderabbitOf([], gate.THREAD_PAGE + 1) }).state, "pending");
  assert.equal(evalGate({ contexts: green(), coderabbit: coderabbitOf([null]) }).state, "pending");
  assert.equal(evalGate({ contexts: green(), coderabbit: coderabbitOf([crThread({ isResolved: false, comments: null })]) }).state, "pending");
  assert.equal(evalGate({ contexts: green(), coderabbit: coderabbitOf([crThread({ isResolved: false, comments: { nodes: [null] } })]) }).state, "pending");
  assert.equal(evalGate({ contexts: green(), coderabbit: coderabbitOf([crThread({ isResolved: false }), null]) }).state, "failure");
});

test("a failed or stale Codex summary never blocks when CodeRabbit reviewed the head cleanly, and only a completed clean Codex review on this head stands in for CodeRabbit", () => {
  const codexQuotaFailed = codexOf([codexComment(HEAD, { status: "failed", has_any_findings: true, has_unresolved_findings: true })]);
  assert.equal(evalGate({ contexts: green(), codex: codexQuotaFailed }).state, "success");

  const notClean = [
    codexOf([]),
    null,
    codexOf([codexComment(HEAD, { status: "running", has_any_findings: null, has_unresolved_findings: null })]),
    codexOf([codexComment("b".repeat(40))]),
    codexOf([codexComment(HEAD, { has_any_findings: true, has_unresolved_findings: true })]),
    codexOf([codexComment(HEAD, { status: "failed", has_any_findings: null, has_unresolved_findings: null })]),
    codexOf([codexComment(HEAD, { has_any_findings: true, has_unresolved_findings: null })]),
    codexOf([codexComment(HEAD, {}, { __typename: "User", login: gate.CODEX_APP })]),
    codexOf([codexComment(HEAD, {}, { __typename: "Bot", login: gate.CODERABBIT_APP })]),
  ];
  for (const codex of notClean) {
    assert.equal(gate.codexPassedOnHead(codex), false, JSON.stringify(codex));
    assert.equal(evalGate({ contexts: [conventions()], codex }).state, "pending", JSON.stringify(codex));
  }
  const older = codexComment("b".repeat(40));
  assert.equal(evalGate({ contexts: [conventions()], codex: codexOf([codexComment(HEAD), older]) }).state, "success");
  assert.equal(evalGate({ contexts: [conventions()], codex: codexOf([codexComment(HEAD, { has_any_findings: true, has_unresolved_findings: false })]) }).state, "success");
});

test("a waived AI review never waives a failed check", () => {
  assert.equal(evalGate({ contexts: [conventions(), run("Mac", "build", { conclusion: "FAILURE" })], labels: [gate.AI_REVIEW_WAIVED] }).state, "failure");
  assert.equal(evalGate({ contexts: [conventions(), run("Mac", "build", { conclusion: "FAILURE" })], labels: [gate.CODEX_WAIVED] }).state, "failure");
  assert.ok(gate.LABEL_SPECS.some((spec) => spec.name === gate.AI_REVIEW_WAIVED));
  assert.ok(gate.LABEL_SPECS.some((spec) => spec.name === gate.CODEX_WAIVED));
  assert.ok(!gate.LABEL_SPECS.some((spec) => spec.name === "greptile-waived"));
});

test("a stale greptile-waived label is harmless: it neither blocks nor waives CodeRabbit", () => {
  assert.equal(evalGate({ contexts: green(), labels: ["greptile-waived"] }).state, "success");
  assert.equal(evalGate({ contexts: [conventions()], labels: ["greptile-waived"] }).state, "pending");
});

test("Land evaluates every repository shard in the same Checks suite", () => {
  const shards = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10].map((n) => run("Checks", `repository, vouch and stale tests (${n}/10)`, { suiteId: 1 }));
  const contexts = [conventions(), coderabbit(), greptile(), ...shards];
  assert.equal(evalGate({ contexts }).state, "success");
  for (const shard of shards) {
    shard.conclusion = "FAILURE";
    assert.equal(evalGate({ contexts }).state, "failure", shard.name);
    shard.conclusion = "SUCCESS";
  }
});

test("a hold label fails the gate, so auto-merge waits without a local list", () => {
  const verdict = evalGate({ contexts: green(), labels: [gate.HOLD] });
  assert.equal(verdict.state, "failure");
  assert.match(verdict.reasons[0], /hold/);
});

test("an unvouched author's PR never lands on its own, even after run-ci, whose skipped builds would read as passed", () => {
  assert.equal(evalGate({ contexts: green(), labels: ["vouch:unvouched"] }).state, "failure");
  assert.equal(evalGate({ contexts: green(), labels: ["vouch:unvouched", "run-ci"] }).state, "failure");
  assert.equal(evalGate({ contexts: green(), labels: ["vouch:denounced", "run-ci"] }).state, "failure");
});

test("a workflow whose jobs haven't all appeared yet keeps the gate waiting", () => {
  const suites = [{ id: 1, status: "IN_PROGRESS", app: "github-actions", workflow: "Checks", event: "pull_request", hasRun: true }];
  const verdict = evalGate({ contexts: green(), suites });
  assert.equal(verdict.state, "pending");
  assert.match(verdict.reasons.join("\n"), /Checks \(starting\)/);
  const ignored = [
    { id: 2, status: "QUEUED", app: "greptile-apps", workflow: "", hasRun: false },
    { id: 3, status: "IN_PROGRESS", app: "github-actions", workflow: "Land", hasRun: true },
    { id: 4, status: "QUEUED", app: "github-actions", workflow: "", hasRun: false },
  ];
  assert.equal(evalGate({ contexts: green(), suites: ignored }).state, "success");
  assert.equal(evalGate({ contexts: green(), suitesComplete: false }).state, "pending");
});

test("CI counts only from a pull_request run", () => {
  assert.equal(evalGate({ contexts: [conventions({ event: "push" }), greptile()] }).state, "pending");
  assert.equal(evalGate({ contexts: [run("Other", "x"), greptile(), { ...conventions(), workflow: "CI lookalike" }] }).state, "pending");
});

test("labels that couldn't all be read never read as green", () => {
  assert.equal(evalGate({ contexts: green(), labelsComplete: false }).state, "pending");
});

test("a draft waits", () => {
  assert.equal(evalGate({ contexts: green(), isDraft: true }).state, "pending");
});

test("a run that started as a draft counts only while the PR is a draft", () => {
  const draft = run("Linux", `identity${gate.DRAFT_RUN}`);
  const skipped = run("Linux", "Linux Desktop verify (x64)", { suiteId: draft.suiteId, conclusion: "SKIPPED" });
  const only = evalGate({ contexts: [...green(), draft, skipped] });
  assert.equal(only.state, "pending");
  assert.match(only.reasons.join("\n"), /Ran only as a draft: Linux/);
  assert.doesNotMatch(evalGate({ contexts: [...green(), draft, skipped], isDraft: true }).reasons.join("\n"), /Ran only as a draft/);
  const ready = run("Linux", "identity", { id: draft.id - 500 });
  assert.equal(evalGate({ contexts: [...green(), draft, skipped, ready] }).state, "success");
  const manual = run("Linux", "identity", { event: "workflow_dispatch" });
  const suiteOf = (context) => ({ id: context.suiteId, status: "COMPLETED", conclusion: "SUCCESS", app: context.app, workflow: context.workflow, event: context.event, hasRun: true });
  const besideManual = evalGate({ contexts: [...green(), draft, skipped, manual], suites: [suiteOf(draft), suiteOf(manual)] });
  assert.equal(besideManual.state, "pending", "a manual run on the same commit isn't the ready pull request run");
  assert.match(besideManual.reasons.join("\n"), /Ran only as a draft: Linux/);
  const failed = run("Linux", "Linux Desktop verify (x64)", { id: draft.id - 499, suiteId: ready.suiteId, conclusion: "FAILURE" });
  assert.equal(evalGate({ contexts: [...green(), draft, skipped, ready, failed] }).state, "failure");
});

test("a head whose workflows haven't started waits instead of passing on an empty list", () => {
  const verdict = evalGate({ contexts: [greptile()] });
  assert.equal(verdict.state, "pending");
  assert.match(verdict.reasons.join("\n"), /CI hasn't started/);
});

test("a failed or cancelled check fails the gate, a skipped one doesn't", () => {
  for (const conclusion of ["FAILURE", "CANCELLED", "TIMED_OUT", "ACTION_REQUIRED", "STARTUP_FAILURE"]) {
    const verdict = evalGate({ contexts: [...green(), run("Desktop", "Desktop crates", { conclusion })] });
    assert.equal(verdict.state, "failure", conclusion);
    assert.match(verdict.reasons.join("\n"), /Desktop \/ Desktop crates/);
  }
  assert.equal(evalGate({ contexts: [...green(), run("Desktop", "Desktop crates", { conclusion: "SKIPPED" })] }).state, "success");
  assert.equal(evalGate({ contexts: [...green(), run("Desktop", "Desktop crates", { conclusion: "NEUTRAL" })] }).state, "success");
});

test("platform builds that are out of scope may be skipped, but not when the scope or a build failed", () => {
  const builds = [["Linux", "Linux Desktop (x64)", 70], ["Windows", "Windows Desktop (x64 build)", 60], ["Windows", "Windows Desktop (x64)", 60], ["Windows", "Windows Desktop (arm64 build)", 60], ["Windows", "Windows Desktop (arm64)", 60]];
  const contexts = [
    ...green(),
    run("Linux", "identity", { suiteId: 70 }),
    run("Windows", "identity", { suiteId: 60 }),
    ...builds.map(([workflow, name, suiteId]) => run(workflow, name, { suiteId, conclusion: "SKIPPED" })),
  ];
  assert.equal(evalGate({ contexts }).state, "success");
  for (const [workflow, name] of [["Linux", "identity"], ["Windows", "identity"], ["Windows", "Windows Desktop (x64 build)"]]) {
    for (const conclusion of ["FAILURE", "CANCELLED"]) {
      const broken = contexts.map((check) => (check.workflow === workflow && check.name === name ? { ...check, conclusion } : check));
      const verdict = evalGate({ contexts: broken });
      assert.equal(verdict.state, "failure", `${workflow} / ${name} ${conclusion}`);
      assert.ok(verdict.reasons.join("\n").includes(name));
    }
  }
});

test("scoped desktop checks accept planned skips but every aggregate must pass", () => {
  const aggregates = ["Desktop crates", "Desktop Linux shards"];
  const skipped = ["Desktop macOS bundle", "Desktop macOS (native)", "Desktop Windows (x64)", "Desktop lint (Windows)"];
  const contexts = [
    ...green(),
    ...aggregates.map((name) => run("Desktop", name, { suiteId: 50 })),
    ...skipped.map((name) => run("Desktop", name, { suiteId: 50, conclusion: "SKIPPED" })),
    run("Linux", "Linux Desktop (x64)"),
    run("Windows", "Windows Desktop (x64)", { suiteId: 60 }),
    run("Windows", "Windows Desktop (arm64)", { suiteId: 60 }),
  ];
  assert.equal(evalGate({ contexts }).state, "success");
  for (const name of aggregates) {
    const failed = contexts.map((check) => check.name === name ? { ...check, conclusion: "FAILURE" } : check);
    assert.equal(evalGate({ contexts: failed }).state, "failure", name);
  }
});

test("a running check waits, and a failure outranks it", () => {
  const running = run("Mac", "build", { status: "IN_PROGRESS", conclusion: "" });
  assert.equal(evalGate({ contexts: [...green(), running] }).state, "pending");
  const verdict = evalGate({ contexts: [...green(), running, run("Linux", "tour", { conclusion: "FAILURE" })] });
  assert.equal(verdict.state, "failure");
  assert.ok(verdict.reasons.some((reason) => /Running: Mac \/ build/.test(reason)));
});

test("only the latest run of a check counts, so a re-run that passed clears an old failure", () => {
  const failed = run("Desktop", "Desktop crates", { conclusion: "FAILURE", id: 10 });
  const passed = run("Desktop", "Desktop crates", { conclusion: "SUCCESS", id: 11 });
  assert.equal(evalGate({ contexts: [...green(), passed, failed] }).state, "success");
  assert.equal(evalGate({ contexts: [...green(), { ...failed, id: 12, suiteId: 12 }, passed] }).state, "failure");
});

test("jobs sharing a name inside one run all count, so a matrix leg's failure isn't hidden", () => {
  const legs = [run("Browser", "browser tests, share ${{ matrix.shard }} of 6", { id: 60, suiteId: 9, conclusion: "FAILURE" }), run("Browser", "browser tests, share ${{ matrix.shard }} of 6", { id: 61, suiteId: 9 })];
  assert.equal(evalGate({ contexts: [...green(), ...legs] }).state, "failure");
  const rerun = run("Browser", "browser tests, share ${{ matrix.shard }} of 6", { id: 70, suiteId: 10 });
  assert.equal(evalGate({ contexts: [...green(), ...legs, rerun] }).state, "success");
});

test("checks with the same name in different workflows are kept apart", () => {
  const verdict = evalGate({ contexts: [...green(), run("Desktop", "gate", { conclusion: "SUCCESS", id: 50 }), run("iOS", "gate", { conclusion: "FAILURE", id: 40 })] });
  assert.equal(verdict.state, "failure");
});

test("commit statuses count: failed fails, pending waits", () => {
  assert.equal(evalGate({ contexts: [...green(), { kind: "status", name: "bug-fix-only", state: "ERROR" }] }).state, "failure");
  assert.equal(evalGate({ contexts: [...green(), { kind: "status", name: "bug-fix-only", state: "PENDING" }] }).state, "pending");
  assert.equal(evalGate({ contexts: [...green(), { kind: "status", name: "bug-fix-only", state: "SUCCESS" }] }).state, "success");
});

test("the gate's own check and the Land workflow's job never block the gate", () => {
  const own = [run("", gate.GATE, { status: "IN_PROGRESS", conclusion: "" }), run("Land", "evaluate", { status: "IN_PROGRESS", conclusion: "" })];
  assert.equal(evalGate({ contexts: [...green(), ...own] }).state, "success");
  assert.equal(evalGate({ contexts: [...green(), run("", gate.GATE, { app: "impostor", conclusion: "FAILURE" })] }).state, "failure");
});

test("a check list that couldn't be read whole never reads as green", () => {
  assert.equal(evalGate({ contexts: green(), complete: false }).state, "pending");
});

test("titles fit and say what blocks", () => {
  assert.equal(gate.gateTitle({ state: "success", reasons: [] }), "Ready to land");
  const long = gate.gateTitle({ state: "pending", reasons: ["x".repeat(400), "y"] });
  assert.ok(long.length <= 120);
  assert.match(long, /^Waiting: x+… \(\+1 more\)$/);
  assert.equal(gate.gateTitle({ state: "failure", reasons: ["On hold"] }), "Blocked: On hold");
});

test("the gate writes only when its verdict changes, and never reopens a finished run", () => {
  const ok = { state: "success", reasons: [] };
  const waiting = { state: "pending", reasons: ["Running: Mac / build"] };
  assert.deepEqual(gate.gatePlan(ok, null), { action: "create", status: "completed", conclusion: "success", title: "Ready to land" });
  const same = { id: 7, status: "COMPLETED", conclusion: "SUCCESS", title: "Ready to land" };
  assert.equal(gate.gatePlan(ok, same).action, "none");
  assert.equal(gate.gatePlan(waiting, same).action, "create");
  const pending = { id: 8, status: "IN_PROGRESS", conclusion: "", title: "Waiting: Running: Mac / build" };
  assert.equal(gate.gatePlan(waiting, pending).action, "none");
  assert.deepEqual(gate.gatePlan(ok, pending), { action: "update", id: 8, status: "completed", conclusion: "success", title: "Ready to land" });
});

test("the newest gate run is the one compared", () => {
  const contexts = [run("", gate.GATE, { id: 3, title: "old" }), run("", gate.GATE, { id: 9, title: "new" }), run("", gate.GATE, { id: 5, app: "impostor" })];
  assert.equal(gate.latestGateRun(contexts).title, "new");
});

test("GraphQL nodes normalize to contexts", () => {
  const check = gate.normalizeContext({
    __typename: "CheckRun",
    databaseId: 4,
    name: "Desktop crates",
    status: "COMPLETED",
    conclusion: "SUCCESS",
    title: null,
    checkSuite: { app: { slug: "github-actions" }, workflowRun: { workflow: { name: "Desktop" } } },
  });
  assert.deepEqual(check, { kind: "check", id: 4, suiteId: 0, app: "github-actions", workflow: "Desktop", event: "", runId: 0, name: "Desktop crates", status: "COMPLETED", conclusion: "SUCCESS", title: "" });
  assert.deepEqual(gate.normalizeContext({ __typename: "StatusContext", context: "bug-fix-only", state: "SUCCESS" }), { kind: "status", name: "bug-fix-only", state: "SUCCESS" });
  assert.equal(gate.normalizeContext({ __typename: "Other" }), null);
  assert.equal(gate.normalizeContext(null), null);
});

function workflowName(text) {
  return /^name: (.+)$/m.exec(text)[1].trim();
}

test("the Land workflow avoids per-check trigger storms and relies on PR events, schedule, and dispatch", () => {
  const land = fs.readFileSync(path.join(WORKFLOWS, "pr-gate.yml"), "utf8");
  const doc = YAML.parse(land);
  assert.deepEqual(Object.keys(doc.on).sort(), ["issue_comment", "issues", "pull_request_target", "push", "schedule", "workflow_dispatch", "workflow_run"]);
  assert.deepEqual(doc.on.workflow_run, { workflows: ["Engine CI"], types: ["completed"] });
  assert.equal(doc.on.check_run, undefined);
  assert.deepEqual(doc.on.issue_comment.types, ["created"]);
  const workflows = fs
    .readdirSync(WORKFLOWS)
    .filter((name) => name.endsWith(".yml") && name !== "pr-gate.yml" && name !== "pr-gate.yml")
    .map((name) => fs.readFileSync(path.join(WORKFLOWS, name), "utf8"))
    .filter((text) => /^ {2}(pull_request|pull_request_target):/m.test(text))
    .map(workflowName);
  assert.ok(workflows.includes(gate.ANCHOR_WORKFLOW));
});

test("the anchor workflow runs on every pull request, with no path filter", () => {
  const text = fs.readFileSync(path.join(WORKFLOWS, "ci.yml"), "utf8");
  assert.equal(workflowName(text), gate.ANCHOR_WORKFLOW);
  assert.match(text, /^ {2}pull_request:\s*$/m);
  const block = /^ {2}pull_request:\n((?: {4}.+\n)*)/m.exec(text);
  assert.ok(!block || !/paths/.test(block[1]), "CI must run on every pull request");
});

test("a merge check left on an open PR never holds the gate, whether it is missing, skipped, running, failed or never started", () => {
  const leftovers = [
    [],
    [mergeCheck({ conclusion: "SKIPPED" })],
    [mergeCheck({ conclusion: "FAILURE" })],
    [mergeCheck({ conclusion: "CANCELLED" })],
    [mergeCheck({ status: "IN_PROGRESS", conclusion: "" })],
    [run("Merge check", "gate", { conclusion: "FAILURE" })],
  ];
  for (const checks of leftovers) assert.deepEqual(evalGate({ contexts: [...green(), ...checks] }), { state: "success", reasons: [] }, JSON.stringify(checks));
  const suite = (workflow, extra) => ({ id: 70, runId: 7, app: "github-actions", workflow, event: "pull_request", hasRun: true, status: "COMPLETED", conclusion: "", ...extra });
  for (const extra of [{ conclusion: "STARTUP_FAILURE" }, { conclusion: "FAILURE" }, { status: "QUEUED" }]) {
    assert.equal(evalGate({ contexts: green(), suites: [suite("Merge check", extra)] }).state, "success", JSON.stringify(extra));
    assert.notEqual(evalGate({ contexts: green(), suites: [suite("Mac", extra)] }).state, "success", JSON.stringify(extra));
  }
  assert.equal(evalGate({ contexts: [...green(), { ...mergeCheck({ conclusion: "FAILURE" }), app: "someone-else" }] }).state, "failure");
});

test("the merge check gives a pull request's code no secret, no write access and no cache others read", () => {
  const text = fs.readFileSync(path.join(WORKFLOWS, "maintenance.yml"), "utf8");
  const doc = YAML.parse(text);
  assert.match(doc.jobs.merged.if, /github.event_name == 'workflow_dispatch' && inputs.task == 'merge'/);
  assert.deepEqual(doc.permissions, { contents: "read" });
  assert.doesNotMatch(JSON.stringify(doc.jobs.merged), /\bsecrets\b|github\.token|GITHUB_TOKEN/);
  for (const job of [doc.jobs.merged]) {
    assert.equal(job["runs-on"], "ubuntu-24.04");
    for (const access of Object.values(job.permissions || {})) assert.equal(access, "read");
    for (const { uses = "", with: inputs = {} } of job.steps) {
      if (uses.startsWith("actions/checkout@")) assert.equal(inputs["persist-credentials"], false);
      assert.doesNotMatch(uses, /^actions\/cache(\/save)?@/);
    }
  }
});

test("the Land workflow never checks out or runs pull request code", () => {
  const land = fs.readFileSync(path.join(WORKFLOWS, "pr-gate.yml"), "utf8");
  assert.match(land, /ref: \$\{\{ github\.event\.repository\.default_branch \}\}/);
  assert.match(land, /persist-credentials: false/);
  for (const job of Object.values(YAML.parse(land).jobs)) for (const step of job.steps.filter((step) => step.uses?.startsWith("actions/checkout@"))) assert.equal(step.with.ref, DEFAULT_BRANCH_REF);
  assert.match(land, /^permissions: \{\}$/m);
  const evaluateJob = /^ {2}evaluate:\n([\s\S]*?)\n {2}sweep:/m.exec(land)[1];
  const sweepJob = /^ {2}sweep:\n([\s\S]*?)\n {2}labels:/m.exec(land)[1];
  const labelsJob = /^ {2}labels:\n([\s\S]*?)\n {2}nudge:/m.exec(land)[1];
  for (const job of [evaluateJob, sweepJob]) {
    assert.doesNotMatch(job, /contents: write|actions: write|pull-requests: write|issues: write/);
    assert.match(job, /checks: write/);
  }
  assert.match(labelsJob, /inputs.task == 'land'.*inputs.sha == ''/);
  assert.doesNotMatch(labelsJob, /checks: write|contents: write/);
  assert.equal(workflowName(land), gate.GATE_WORKFLOW);
});

test("the gate filters label events to gate labels while polling checks and Codex inside serve()", () => {
  const land = fs.readFileSync(path.join(WORKFLOWS, "pr-gate.yml"), "utf8");
  const doc = YAML.parse(land);
  assert.deepEqual(doc.on.pull_request_target, { types: ["opened", "edited", "reopened", "synchronize", "ready_for_review", "converted_to_draft", "labeled", "unlabeled", "closed"] });
  assert.deepEqual(doc.on.workflow_run, { workflows: ["Engine CI"], types: ["completed"] });
  assert.equal(doc.on.check_run, undefined);
  assert.deepEqual(doc.on.issue_comment.types, ["created"]);
  const condition = doc.jobs.evaluate.if;
  assert.match(condition, /^github\.event_name == 'pull_request_target' &&/);
  assert.match(doc.jobs.sweep.if, /inputs.task == 'land'.*github.event.schedule/);
  assert.match(condition, /github\.event\.action != 'labeled' && github\.event\.action != 'unlabeled'/);
  assert.ok(`${gate.CODEX_APP}[bot]` === "chatgpt-codex-connector[bot]");
  assert.doesNotMatch(String(doc.jobs.labels.if), /issue_comment/);
  assert.equal(doc.jobs.nudge.if, "github.event_name == 'pull_request_target' && contains(fromJSON('[\"opened\",\"synchronize\",\"reopened\",\"ready_for_review\"]'), github.event.action)");
});

test("the labels the gate reads are the ones that re-run it", () => {
  const land = fs.readFileSync(path.join(WORKFLOWS, "pr-gate.yml"), "utf8");
  for (const name of [gate.HOLD, gate.AI_REVIEW_WAIVED, gate.CODEX_WAIVED, gate.UI_APPROVED, "vouch:trusted", "vouch:unvouched", "vouch:denounced"]) assert.ok(land.includes(`"${name}"`), name);
});

test(".coderabbit.yaml enables automatic reviews for non-draft vouched or run-ci PRs", () => {
  const config = YAML.parse(fs.readFileSync(path.resolve(__dirname, "..", "..", ".coderabbit.yaml"), "utf8"));
  assert.equal(config.reviews?.auto_review?.enabled, true);
  assert.equal(config.reviews?.auto_review?.drafts, false);
  assert.deepEqual(config.reviews?.auto_review?.labels, ["vouch:trusted", "run-ci"]);
});


test("events map to the head and the pull requests they name", () => {
  assert.deepEqual(gate.eventTargets("pull_request_target", { pull_request: { number: 5, head: { sha: "s5" } } }), { sha: "s5", numbers: [5] });
  assert.deepEqual(gate.eventTargets("workflow_run", { workflow_run: { head_sha: "abc", pull_requests: [] } }), { sha: "abc", numbers: [] });
  assert.deepEqual(gate.eventTargets("check_run", { check_run: { head_sha: "def", pull_requests: [{ number: 2, head: { sha: "def" } }, { number: 3, head: { sha: "old" } }] } }), { sha: "def", numbers: [2] });
  assert.deepEqual(gate.eventTargets("issue_comment", { issue: { number: 7, pull_request: { url: "u" } } }), { pull: 7 });
  assert.deepEqual(gate.eventTargets("issue_comment", { issue: { number: 8 } }), { pull: null });
  assert.deepEqual(gate.eventTargets("schedule", {}), { sweep: true });
  assert.deepEqual(gate.eventTargets("workflow_dispatch", {}), { sweep: true });
});

const sha = (n) => String(n).repeat(40).slice(0, 40);
const conventionsNode = { __typename: "CheckRun", databaseId: 3, name: "checks", status: "COMPLETED", conclusion: "SUCCESS", checkSuite: { databaseId: 30, app: { slug: "github-actions" }, workflowRun: { databaseId: 300, event: "pull_request", workflow: { name: "CI" } } } };
const coderabbitNode = { __typename: "CheckRun", databaseId: 5, name: "CodeRabbit", status: "COMPLETED", conclusion: "SUCCESS", title: "Finished", checkSuite: { databaseId: 25, app: { slug: "coderabbitai" }, workflowRun: null } };
const greptileNode = { __typename: "CheckRun", databaseId: 2, name: "Greptile Review", status: "COMPLETED", conclusion: "SUCCESS", checkSuite: { databaseId: 20, app: { slug: "greptile-apps" }, workflowRun: null } };
const linkedNode = { __typename: "CheckRun", databaseId: 4, name: "linked-issue", status: "COMPLETED", conclusion: "SUCCESS", checkSuite: { databaseId: 31, app: { slug: "github-actions" }, workflowRun: { databaseId: 301, event: "pull_request_target", workflow: { name: "Linked issue" } } } };
const failedNode = { __typename: "CheckRun", databaseId: 40, name: "late", status: "COMPLETED", conclusion: "FAILURE", checkSuite: { databaseId: 41, app: { slug: "github-actions" }, workflowRun: { databaseId: 400, event: "pull_request", workflow: { name: "Mac" } } } };
const gateNode = (status, conclusion, title, id = 9) => ({ __typename: "CheckRun", databaseId: id, name: gate.GATE, status, conclusion, title, checkSuite: { databaseId: 90, app: { slug: "github-actions" }, workflowRun: null } });

function graphNode({ number = 1, state = "OPEN", isDraft = false, head = sha(number), baseOid = sha(9), labels = [], defaultLabels = ["vouch:trusted", "land"], contexts = [conventionsNode, coderabbitNode, greptileNode], hasNextPage = false, oid, updatedAt = new Date().toISOString(), suites = [], autoMerge = false, base = "main", repoName = "o/r", body = "Closes #12", bodyHTML = `<p>${body}</p>`, closing = [12], closingTotal, author = { __typename: "User", login: "someone" }, files = ["crates/state/src/lib.rs"], fileTotal, moreFiles = false, fileCursor = "f1", codex = null, comments, reviewThreads = { totalCount: 0, nodes: [] } } = {}) {
  const allLabels = [...defaultLabels, ...labels];
  return {
    number,
    updatedAt,
    state,
    isDraft,
    headRefOid: head,
    baseRefName: base,
    baseRefOid: baseOid,
    body,
    bodyHTML,
    author,
    baseRepository: { nameWithOwner: repoName, defaultBranchRef: { name: "main" } },
    closingIssuesReferences: { totalCount: closingTotal === undefined ? closing.length : closingTotal, nodes: closing.map((issue) => (typeof issue === "number" ? { number: issue, repository: { nameWithOwner: repoName } } : issue)) },
    files: { totalCount: fileTotal === undefined ? files.length + (moreFiles ? 1 : 0) : fileTotal, pageInfo: { hasNextPage: moreFiles, endCursor: moreFiles ? fileCursor : null }, nodes: files.map((file) => ({ path: file })) },
    autoMergeRequest: autoMerge ? { enabledAt: updatedAt } : null,
    labels: { totalCount: allLabels.length, nodes: allLabels.map((name) => ({ name })) },
    comments: comments || { totalCount: codex ? 1 : 0, nodes: codex ? [codexComment(head, codex)] : [] },
    reviewThreads,
    commits: { nodes: [{ commit: { oid: oid || head, checkSuites: { totalCount: suites.length, nodes: suites }, statusCheckRollup: { contexts: { pageInfo: { hasNextPage, endCursor: "c" }, nodes: contexts } } } }] },
  };
}

function fakeGithub({ pulls = {}, search = {}, queue = [], sweepPages = [], listPages = [[]], pages = {}, issues = {}, issueError = null, pullError = null, filePages = {}, threadPages = {}, threadError = null, prFiles = {}, prFilesError = null, revisions = {}, uiBlobs = {}, budget = () => ({ remaining: 5000, resetAt: "2026-12-22T02:00:00Z" }) } = {}) {
  const calls = [];
  const sweepQueue = [...sweepPages];
  const listQueue = [...listPages];
  const knownSweep = new Map();
  const rows = new Map();
  const listed = (nodes) => {
    for (const node of nodes) if (node && node.commits) rows.set(node.number, node);
    return nodes;
  };
  for (const page of sweepPages || []) {
    for (const item of (page && page.nodes) || []) if (item && item.number) knownSweep.set(item.number, item);
  }
  const rest = {
    repos: { compareCommitsWithBasehead: async () => ({ data: { merge_base_commit: { sha: sha(9) } } }) },
    checks: {
      create: async (params) => calls.push({ kind: "create", params }),
      update: async (params) => calls.push({ kind: "update", params }),
    },
    issues: {
      getLabel: async ({ name }) => ({ data: gate.LABEL_SPECS.find((spec) => spec.name === name) }),
      createLabel: async (params) => calls.push({ kind: "label", params }),
    },
    pulls: {
      listFiles: async (params) => {
        calls.push({ kind: "listFiles", params });
        if (prFilesError) throw prFilesError;
        const entry = prFiles[params.pull_number];
        if (typeof entry === "function") return entry(params);
        return { data: entry || [] };
      },
    },
  };
  const answer = (query, variables) => fake.answer(query, variables);
  const fake = {
    calls,
    paginate: async (method, params, mapFn) => {
      const results = [];
      let page = 1;
      let stopped = false;
      const done = () => {
        stopped = true;
      };
      while (!stopped) {
        const response = await method({ ...params, page });
        const chunk = mapFn ? mapFn(response, done) : response.data;
        if (Array.isArray(chunk)) results.push(...chunk);
        const link = response && response.headers && typeof response.headers.link === "string" ? response.headers.link : "";
        if (!link || !/rel="next"/.test(link)) break;
        page += 1;
      }
      return results;
    },
    graphql: async (query, variables) => ({ rateLimit: budget(), ...(await answer(query, variables)) }),
    answer: async (query, variables) => {
      calls.push({ kind: "graphql", query, variables });
      if (query.includes("object(expression:")) return { repository: uiBlobs };
      if (query.includes("issueOrPullRequest")) {
        if (issueError) throw issueError;
        const repository = {};
        const errors = [];
        for (const [, alias, number] of query.matchAll(/(i\d+): issueOrPullRequest\(number: (\d+)\)/g)) {
          const kind = issues[number];
          repository[alias] = kind ? { __typename: kind } : null;
          if (!kind) errors.push({ type: "NOT_FOUND", path: ["repository", alias], message: `Could not resolve to an issue or pull request with the number of ${number}.` });
        }
        if (errors.length) throw Object.assign(new Error(errors[0].message), { errors, data: { repository } });
        return { repository };
      }
      if (query.includes("associatedPullRequests")) {
        return { repository: { object: { associatedPullRequests: { nodes: (search[variables.sha] || []).map((number) => ({ number, state: "OPEN", headRefOid: variables.sha })) } } } };
      }
      if (query.includes("headRefOid reviewThreads(first:")) {
        if (threadError) throw threadError;
        const [head, nodes, more, pageInfo, totalCount] = (threadPages[variables.number] || {})[variables.after] || [null, null, false];
        if (!nodes) throw new Error(`no thread page after ${variables.after}`);
        const reviewThreads = { nodes };
        if (totalCount !== undefined) reviewThreads.totalCount = totalCount;
        if (pageInfo === undefined) reviewThreads.pageInfo = { hasNextPage: more, endCursor: more ? `${variables.after}+` : null };
        else if (pageInfo !== null) reviewThreads.pageInfo = pageInfo;
        return { repository: { pullRequest: { headRefOid: head, reviewThreads } } };
      }
      if (query.includes("headRefOid baseRefOid files(")) {
        const [head, paths, more, pageInfo, baseOid = sha(9), totalCount] = (filePages[variables.number] || {})[variables.after] || [null, null, false];
        if (!paths) throw new Error(`no file page after ${variables.after}`);
        const files = { nodes: paths.map((file) => ({ path: file })) };
        if (totalCount !== undefined) files.totalCount = totalCount;
        if (pageInfo === undefined) files.pageInfo = { hasNextPage: more, endCursor: more ? `${variables.after}+` : null };
        else if (pageInfo !== null) files.pageInfo = pageInfo;
        return { repository: { pullRequest: { headRefOid: head, baseRefOid: baseOid, files } } };
      }
      if (query.includes("headRefOid baseRefOid }")) {
        const override = revisions[variables.number];
        const value = typeof override === "function" ? override(variables) : override;
        const known = value !== undefined ? value : pulls[variables.number] || knownSweep.get(variables.number) || null;
        return { repository: { pullRequest: known ? { headRefOid: known.headRefOid, baseRefOid: known.baseRefOid } : null } };
      }
      if (/p\d+: pullRequest\(number: \d+\)/.test(query)) {
        if (pullError) throw pullError;
        const numbers = [...query.matchAll(/p(\d+): pullRequest\(/g)].map(([, number]) => Number(number));
        return { repository: Object.fromEntries(numbers.map((number) => [`p${number}`, rows.get(number) || pulls[number] || null])) };
      }
      if (query.includes("pullRequest(number")) {
        if (pullError) throw pullError;
        if (variables.after && pages[variables.number]) return { repository: { pullRequest: pages[variables.number] } };
        return { repository: { pullRequest: pulls[variables.number] || null } };
      }
      if (query.includes('labels: ["land"]')) {
        return { repository: { pullRequests: { pageInfo: { hasNextPage: false }, nodes: listed(typeof queue === "function" ? queue() : queue) } } };
      }
      if (query.includes("autoMergeRequest { enabledAt } }")) {
        const page = sweepQueue.shift() || { nodes: [] };
        const nodes = listed([...page.nodes, ...(page.more ? [] : listQueue.shift() || [])]);
        return { repository: { pullRequests: { pageInfo: { hasNextPage: page.more || false, endCursor: "p" }, nodes } } };
      }
      throw new Error("unexpected query");
    },
    hook: { after: () => {} },
    rest,
  };
  return fake;
}

const REPO = { owner: "o", repo: "r" };
const writes = (github) => github.calls.filter((call) => call.kind === "create" || call.kind === "update");

test("a comment on a PR gates that PR's current head, and a comment on an issue gates nothing", async () => {
  const github = fakeGithub({ pulls: { 5: graphNode({ number: 5 }) } });
  await gate.run({ github, context: { repo: REPO, eventName: "issue_comment", payload: { issue: { number: 5, pull_request: { url: "u" } }, comment: { user: { login: "chatgpt-codex-connector[bot]" } } } }, core: null });
  const [create] = writes(github);
  assert.equal(create.params.head_sha, sha(5));
  assert.equal(create.params.conclusion, "success");
  const blocked = fakeGithub({ pulls: { 6: graphNode({ number: 6, reviewThreads: { totalCount: 1, nodes: [crThread({ isResolved: false })] } }) } });
  await gate.run({ github: blocked, context: { repo: REPO, eventName: "issue_comment", payload: { issue: { number: 6, pull_request: { url: "u" } } } }, core: null });
  assert.equal(writes(blocked)[0].params.conclusion, "failure");
  const issue = fakeGithub();
  await gate.run({ github: issue, context: { repo: REPO, eventName: "issue_comment", payload: { issue: { number: 9 } } }, core: null });
  assert.deepEqual(issue.calls, []);
});

test("a PR with no CodeRabbit check and only an older Codex summary waits for CodeRabbit on the new head", async () => {
  const github = fakeGithub({ pulls: { 5: graphNode({ number: 5, contexts: [conventionsNode], comments: { totalCount: 1, nodes: [codexComment(sha(4))] } }) } });
  await gate.gateHead(github, REPO, sha(5), [5], null);
  const [create] = writes(github);
  assert.equal(create.params.status, "in_progress");
  assert.match(create.params.output.title, /^Waiting: CodeRabbit hasn't finished reviewing this head/);
});

test("a pull request event writes the gate on its head", async () => {
  const github = fakeGithub({ pulls: { 5: graphNode({ number: 5 }) } });
  await gate.run({ github, context: { repo: REPO, eventName: "pull_request_target", payload: { pull_request: { number: 5, head: { sha: sha(5) } } } }, core: null });
  const [create] = writes(github);
  assert.equal(create.params.head_sha, sha(5));
  assert.equal(create.params.name, "Land gate");
  assert.equal(create.params.conclusion, "success");
});

test("two open PRs on one head share the strictest verdict, so a hold on either holds both", async () => {
  const github = fakeGithub({ pulls: { 5: graphNode({ number: 5, head: sha(7) }), 6: graphNode({ number: 6, head: sha(7), labels: ["hold"] }) }, search: { [sha(7)]: [5, 6] } });
  await gate.gateHead(github, REPO, sha(7), [5], null);
  const [create] = writes(github);
  assert.equal(create.params.conclusion, "failure");
  assert.match(create.params.output.summary, /#6: On hold/);
});

test("an event re-reads the PR, so a verdict is never written for a head the PR left", async () => {
  const github = fakeGithub({ pulls: { 5: graphNode({ number: 5, head: sha(8) }) } });
  await gate.gateHead(github, REPO, sha(5), [5], null);
  assert.deepEqual(writes(github), []);
});

test("a pending verdict updates the open gate run instead of adding one", async () => {
  const github = fakeGithub({ pulls: { 1: graphNode({ codex: null, contexts: [conventionsNode, gateNode("IN_PROGRESS", null, "Waiting: x", 77)] }) } });
  await gate.gateHead(github, REPO, sha(1), [1], null);
  const [update] = writes(github);
  assert.equal(update.kind, "update");
  assert.equal(update.params.check_run_id, 77);
  assert.equal(update.params.status, "in_progress");
  assert.equal(update.params.conclusion, undefined);
});

test("an unchanged verdict writes nothing, which keeps the token's budget", async () => {
  const github = fakeGithub({ pulls: { 1: graphNode({ contexts: [conventionsNode, coderabbitNode, greptileNode, gateNode("COMPLETED", "SUCCESS", "Ready to land")] }) } });
  await gate.gateHead(github, REPO, sha(1), [1], null);
  assert.deepEqual(writes(github), []);
});

test("a closed pull request is left alone", async () => {
  const github = fakeGithub({ pulls: { 1: graphNode({ state: "MERGED" }) } });
  await gate.gateHead(github, REPO, sha(1), [1], null);
  assert.deepEqual(writes(github), []);
});

test("checks past the first page are read before judging", async () => {
  const github = fakeGithub({ pulls: { 1: graphNode({ hasNextPage: true }) }, pages: { 1: graphNode({ contexts: [failedNode] }) } });
  const pull = await gate.readPull(github, REPO, 1);
  assert.equal(gate.evaluate(pull).state, "failure");
  assert.equal(github.calls.filter((call) => call.kind === "graphql")[1].variables.after, "c");
});

test("a head that moved between pages is never read as complete", async () => {
  const moved = fakeGithub({ pulls: { 1: graphNode({ head: sha(2), oid: sha(3) }) } });
  assert.equal((await gate.readPull(moved, REPO, 1)).complete, false);
  const mid = fakeGithub({ pulls: { 1: graphNode({ hasNextPage: true }) }, pages: { 1: graphNode({ head: sha(4) }) } });
  assert.equal((await gate.readPull(mid, REPO, 1)).complete, false);
});

test("a fork's run, which lists no pull requests, is found by its head", async () => {
  const github = fakeGithub({ search: { [sha(4)]: [4] } });
  assert.deepEqual(await gate.openPullsAtHead(github, REPO, sha(4)), [4]);
  assert.equal(github.calls[0].variables.sha, sha(4));
  assert.deepEqual(await gate.openPullsAtHead(github, REPO, "not-a-sha"), []);
});

test("the sweep hands on only the heads whose verdict changed", async () => {
  const github = fakeGithub({
    sweepPages: [{ nodes: [graphNode({ number: 1, contexts: [conventionsNode, coderabbitNode, greptileNode, gateNode("COMPLETED", "SUCCESS", "Ready to land")] }), graphNode({ number: 2, labels: ["hold"] }), graphNode({ number: 3, hasNextPage: true })] }],
  });
  const changed = [];
  await gate.sweep(github, REPO, null, { write: async (head) => { changed.push(head); } });
  assert.deepEqual(changed, [sha(2), sha(3)]);
  assert.deepEqual(writes(github), []);
});

test("the sweep only updates a stale ui-approved description and creates the label if missing", async () => {
  const spec = gate.LABEL_SPECS.find((label) => label.name === gate.UI_APPROVED);
  assert.match(spec.description, /human contributor or maintainer.*explicit request in chat/);
  const context = { repo: REPO, eventName: "schedule", payload: {} };
  for (const description of ["Outdated", spec.description, undefined]) {
    const github = fakeGithub({ sweepPages: [{ nodes: [] }] });
    const updates = [];
    github.rest.issues.getLabel = async ({ name }) => {
      if (name !== spec.name) return { data: { description: "Custom" } };
      if (description === undefined) throw Object.assign(new Error("Missing"), { status: 404 });
      return { data: { description } };
    };
    github.rest.issues.updateLabel = async (params) => updates.push(params);
    await gate.labels({ github, context });
    assert.deepEqual(updates, description === "Outdated" ? [{ ...REPO, name: spec.name, description: spec.description }] : []);
    assert.deepEqual(github.calls.filter((call) => call.kind === "label"), description === undefined ? [{ kind: "label", params: { ...REPO, ...spec } }] : []);
  }
});

test("a scheduled run writes changed verdicts itself, and a dispatched run gates the head it names", async () => {
  const github = fakeGithub({ sweepPages: [{ nodes: [graphNode({ number: 2, labels: ["hold"] })] }], pulls: { 2: graphNode({ number: 2, labels: ["hold"] }) }, search: { [sha(2)]: [2] } });
  await gate.sweep(github, REPO, null, { write: (head, numbers) => gate.gateHead(github, REPO, head, numbers, null) });
  assert.deepEqual(writes(github).map(({ params }) => [params.head_sha, params.conclusion]), [[sha(2), "failure"]]);
  await assert.rejects(gate.run({ github, context: { repo: REPO, eventName: "schedule", payload: {} }, core: null }), /serve it/);
  await gate.run({ github, context: { repo: REPO, eventName: "workflow_dispatch", payload: {} }, core: null, sha: sha(2) });
  assert.equal(writes(github)[0].params.head_sha, sha(2));
  await assert.rejects(gate.run({ github, context: { repo: REPO, eventName: "workflow_dispatch", payload: {} }, core: null, sha: "main; echo" }), /isn't a commit id/);
});

const serveClock = () => {
  let at = Date.parse("2026-12-22T01:00:00Z");
  const start = at;
  return { now: () => at, sleep: async (ms) => { at += ms; }, minutes: () => (at - start) / 60_000 };
};
const written = (github) => writes(github).map(({ params }) => `${(params.head_sha || "").slice(0, 1)}:${params.conclusion || params.status}`);
const greenGate = () => gateNode("COMPLETED", "SUCCESS", "Ready to land");
const runningNode = { ...failedNode, status: "IN_PROGRESS", conclusion: null };
const waitingGate = () => gateNode("IN_PROGRESS", null, "Waiting: Running: Mac / late");
const finishedElsewhere = { repo: REPO, eventName: "workflow_run", payload: { workflow_run: { head_sha: sha(8), pull_requests: [] } } };

test("each PR's events are judged on their own while one sweep reads all the PRs an event could have changed", async () => {
  const doc = YAML.parse(fs.readFileSync(path.join(WORKFLOWS, "pr-gate.yml"), "utf8"));
  assert.deepEqual(doc.jobs.evaluate.concurrency, { group: "land-gate-pr-${{ github.event.pull_request.number }}", "cancel-in-progress": true });
  assert.deepEqual(doc.jobs.sweep.concurrency, { group: "land-gate-sweep", "cancel-in-progress": false });
  const release = fs.readFileSync(path.join(WORKFLOWS, "release.yml"), "utf8");
  assert.deepEqual(YAML.parse(release).jobs.publish.needs, ["generalized-tests", "macos", "linux", "windows", "perf-gate"]);
  assert.deepEqual(Object.entries(doc.jobs).filter(([, job]) => job.permissions.checks === "write").map(([name]) => name), ["evaluate", "sweep"]);
  assert.ok(doc.jobs.sweep["timeout-minutes"] * 60_000 > gate.PASS_LIMIT_MS);
  const clock = serveClock();
  const updatedAt = new Date(clock.now() - 15 * 60_000).toISOString();
  const ready = graphNode({ number: 1 });
  const unlabelled = graphNode({ number: 2, defaultLabels: ["vouch:trusted"], updatedAt, contexts: [conventionsNode, greenGate()] });
  const github = fakeGithub({ queue: [ready], sweepPages: [{ nodes: [unlabelled] }, { nodes: [] }, { nodes: [] }], pulls: { 1: ready, 2: unlabelled } });
  github.rest.checks.create = async (params) => {
    github.calls.push({ kind: "create", params });
    if (params.head_sha === sha(1)) ready.commits.nodes[0].commit.statusCheckRollup.contexts.nodes.push(greenGate());
  };
  await gate.serve({ github, context: finishedElsewhere, core: null, ...clock });
  assert.deepEqual(written(github), ["1:success", "2:failure"]);
});

test("a green written from a read that a hold overtook is replaced, even when the hold's own verdict isn't listed yet", async () => {
  const before = graphNode({ number: 5 });
  const after = graphNode({ number: 5, labels: ["hold"], contexts: [conventionsNode, greptileNode, gateNode("COMPLETED", "FAILURE", "Blocked: On hold: remove the `hold` label to land")] });
  const pulls = { 5: before };
  const github = fakeGithub({ pulls });
  github.rest.checks.create = async (params) => {
    github.calls.push({ kind: "create", params });
    pulls[5] = after;
  };
  const plan = await gate.gateHead(github, REPO, sha(5), [5], null);
  assert.deepEqual(written(github), ["5:success", "5:failure"]);
  assert.equal(plan.conclusion, "failure");
});

test("a waiting PR is read again every minute until its checks finish, without another run", async () => {
  const clock = serveClock();
  const pull = graphNode({ number: 1, contexts: [conventionsNode, coderabbitNode, runningNode, waitingGate()] });
  const github = fakeGithub({ queue: () => {
    if (clock.minutes() >= 7) pull.commits.nodes[0].commit.statusCheckRollup.contexts.nodes = [conventionsNode, coderabbitNode, { ...failedNode, conclusion: "SUCCESS" }, writes(github).length ? greenGate() : waitingGate()];
    return [pull];
  }, sweepPages: Array.from({ length: 20 }, () => ({ nodes: [] })), pulls: { 1: pull } });
  await gate.serve({ github, context: finishedElsewhere, core: null, ...clock });
  assert.deepEqual(writes(github).map(({ kind, params }) => [kind, params.conclusion]), [["update", "success"]]);
  assert.equal(clock.minutes(), 8);
});

test("serve() turns a PR green within two minutes after its last check and Codex review finish, with no workflow_run or issue_comment trigger", async () => {
  const clock = serveClock();
  const pull = graphNode({
    number: 11,
    head: sha(11),
    codex: { status: "running", has_any_findings: null, has_unresolved_findings: null },
    contexts: [conventionsNode, runningNode],
  });
  let gateWritten = null;
  let greenAtMinute = null;
  const syncContexts = () => {
    const check = clock.minutes() >= 4 ? { ...failedNode, conclusion: "SUCCESS" } : runningNode;
    pull.commits.nodes[0].commit.statusCheckRollup.contexts.nodes = gateWritten ? [conventionsNode, check, gateWritten] : [conventionsNode, check];
    if (clock.minutes() >= 6) {
      pull.comments = { totalCount: 1, nodes: [codexComment(sha(11), { status: "completed", has_any_findings: false, has_unresolved_findings: false })] };
    }
  };
  const github = fakeGithub({
    queue: () => {
      syncContexts();
      return [pull];
    },
    sweepPages: Array.from({ length: 20 }, () => ({ nodes: [] })),
    pulls: { 11: pull },
  });
  const recordGate = (kind) => async (params) => {
    github.calls.push({ kind, params });
    gateWritten = gateNode(params.status === "completed" ? "COMPLETED" : "IN_PROGRESS", params.conclusion ? params.conclusion.toUpperCase() : null, params.output.title, 77);
    if (params.conclusion === "success") greenAtMinute = clock.minutes();
  };
  github.rest.checks.create = recordGate("create");
  github.rest.checks.update = recordGate("update");
  const prContext = { repo: REPO, eventName: "pull_request_target", payload: { pull_request: { number: 11, head: { sha: sha(11) }, updated_at: new Date(clock.now()).toISOString() } } };
  await gate.serve({ github, context: prContext, core: null, ...clock });
  assert.equal(greenAtMinute, 6);
  assert.ok(greenAtMinute - 6 <= 2);
  assert.equal(writes(github).at(-1).params.conclusion, "success");
});

test("a shepherd wake dispatch gates both fork PRs (missing from associatedPullRequests) and reruns of failed jobs", async () => {
  const dispatch = { repo: REPO, eventName: "workflow_dispatch", payload: {} };
  const forkHead = sha(42);
  const forkPull = graphNode({ number: 42, head: forkHead, contexts: [conventionsNode, coderabbitNode, waitingGate()] });
  const forkGithub = fakeGithub({ pulls: { 42: forkPull }, search: { [forkHead]: [] }, sweepPages: [{ nodes: [] }, { nodes: [] }] });
  await gate.serve({ github: forkGithub, context: dispatch, core: null, sha: forkHead, numbers: "42", ...serveClock() });
  assert.deepEqual(writes(forkGithub).map(({ kind, params }) => [kind, params.conclusion]), [["update", "success"]]);

  const rerunHead = sha(43);
  const passedRerun = { ...failedNode, databaseId: 90, checkSuite: { ...failedNode.checkSuite, databaseId: 91 }, conclusion: "SUCCESS" };
  const rerunPull = graphNode({ number: 43, head: rerunHead, contexts: [conventionsNode, coderabbitNode, failedNode, passedRerun, gateNode("COMPLETED", "FAILURE", "Blocked: Failed: Mac / late")] });
  const rerunGithub = fakeGithub({ pulls: { 43: rerunPull }, sweepPages: [{ nodes: [] }, { nodes: [] }] });
  await gate.serve({ github: rerunGithub, context: dispatch, core: null, sha: rerunHead, numbers: "43", ...serveClock() });
  assert.deepEqual(writes(rerunGithub).map(({ kind, params }) => [kind, params.conclusion]), [["create", "success"]]);
});

test("a hold added between passes turns a green head red, and a stale read never turns it green again", async () => {
  const clock = serveClock();
  const before = graphNode({ number: 1 });
  const held = graphNode({ number: 1, labels: ["hold"] });
  const github = fakeGithub({ queue: [before], sweepPages: [{ nodes: [] }, { nodes: [] }, { nodes: [] }], pulls: { 1: held } });
  await gate.sweep(github, REPO, null, { autoMerge: false, now: clock.now(), write: (head, numbers) => gate.gateHead(github, REPO, head, numbers, null) });
  assert.deepEqual(written(github), ["1:failure"]);
});

test("a request that hangs ends the whole run, so a late answer can't write after the next run has started", async () => {
  const armed = [];
  const clock = { ...serveClock(), watchdog: (ms) => { const timer = { ms, on: true }; armed.push(timer); return () => { timer.on = false; }; } };
  await gate.serve({ github: fakeGithub({ sweepPages: [{ nodes: [] }, { nodes: [] }] }), context: finishedElsewhere, core: null, ...clock });
  assert.equal(armed.length, 3);
  assert.deepEqual(armed.filter(({ ms, on }) => on || ms !== gate.SILENCE_LIMIT_MS), []);
  const script = `const gate = require(${JSON.stringify(path.join(__dirname, "gate.cjs"))});
    const keepAlive = setInterval(() => {}, 1000);
    const { setTimeout: real } = globalThis;
    globalThis.setTimeout = (run, ms) => real(run, ms / 1_000);
    gate.serve({ github: { hook: { after: () => {} }, graphql: () => new Promise(() => {}) }, context: { repo: { owner: "o", repo: "r" }, eventName: "schedule", payload: {} }, core: null });`;
  const hung = require("node:child_process").spawnSync(process.execPath, ["-e", script], { encoding: "utf8", timeout: 20_000 });
  assert.equal(hung.status, 1);
  assert.match(hung.stdout, /::error::GitHub answered nothing for 2 minutes/);
});

test("two PRs on one settled head count as nothing changed, still wait when it waits, and a bad dispatch input fails", async () => {
  for (const [contexts, waits] of [[[conventionsNode, coderabbitNode, greenGate()], false], [[conventionsNode, coderabbitNode, runningNode, waitingGate()], true]]) {
    const pair = [5, 6].map((number) => graphNode({ number, head: sha(7), contexts }));
    const title = waits ? "Waiting: #5: Running: Mac / late (+1 more)" : "Ready to land";
    for (const pull of pair) pull.commits.nodes[0].commit.statusCheckRollup.contexts.nodes = contexts.map((node) => (node.name === gate.GATE ? { ...node, title } : node));
    const github = fakeGithub({ queue: pair, sweepPages: [{ nodes: [] }], pulls: { 5: pair[0], 6: pair[1] }, search: { [sha(7)]: [5, 6] } });
    const result = await gate.sweep(github, REPO, null, { autoMerge: false, write: (head, numbers) => gate.gateHead(github, REPO, head, numbers, null) });
    assert.deepEqual([result, writes(github)], [{ changed: [], waiting: waits }, []]);
  }
  const dispatch = { repo: REPO, eventName: "workflow_dispatch", payload: {} };
  const unread = fakeGithub({ sweepPages: [{ nodes: [] }, { nodes: [] }], pullError: new Error("Server Error") });
  await assert.rejects(gate.serve({ github: unread, context: dispatch, core: null, sha: sha(4), numbers: "4", ...serveClock() }), /Server Error/);
  assert.deepEqual(written(unread), ["4:in_progress"]);
  await assert.rejects(gate.serve({ github: fakeGithub(), context: dispatch, core: null, sha: "main; echo", ...serveClock() }), /isn't a commit id/);
  await assert.rejects(gate.serve({ github: fakeGithub(), context: dispatch, core: null, sha: sha(1), numbers: "x", ...serveClock() }), /isn't a list of PR numbers/);
});

test("every answer from GitHub, REST or GraphQL, restarts the watchdog, and none does between passes", async () => {
  let answered;
  let running = 0;
  const armed = [];
  const watchdog = () => { running += 1; armed.push(running); return () => { running -= 1; }; };
  const github = fakeGithub({ queue: () => { answered(); answered(); return []; }, sweepPages: [{ nodes: [] }, { nodes: [] }] });
  github.hook = { after: (name, run) => { assert.equal(name, "request"); answered = run; } };
  const clock = serveClock();
  const sleep = async (ms) => { assert.equal(running, 0); answered(); assert.equal(running, 0); await clock.sleep(ms); };
  await gate.serve({ github, context: finishedElsewhere, core: null, ...clock, sleep, watchdog });
  assert.deepEqual([running, armed.length, Math.max(...armed)], [0, 7, 1]);
});

test("a run that waited hours for a runner still reads a PR that lost its land label while it waited", async () => {
  const hours = 60 * 60_000;
  for (const [name, payload] of [["workflow_run", (at) => ({ workflow_run: { ...finishedElsewhere.payload.workflow_run, updated_at: at } })], ["check_run", (at) => ({ check_run: { head_sha: sha(8), completed_at: at } })], ["issue_comment", (at) => ({ issue: { number: 9 }, comment: { updated_at: at } })], ["pull_request_target", (at) => ({ pull_request: { number: 8, head: { sha: sha(8) }, updated_at: at } })]]) {
    const clock = serveClock();
    const unlabelled = graphNode({ number: 2, defaultLabels: ["vouch:trusted"], updatedAt: new Date(clock.now() - 3 * hours - 5 * 60_000).toISOString(), contexts: [conventionsNode, greenGate()] });
    const github = fakeGithub({ sweepPages: [{ nodes: [unlabelled] }, { nodes: [] }, { nodes: [] }], pulls: { 2: unlabelled, 8: graphNode({ number: 8, state: "CLOSED" }) } });
    await gate.serve({ github, context: { repo: REPO, eventName: name, payload: payload(new Date(clock.now() - 3 * hours).toISOString()) }, core: null, ...clock });
    assert.deepEqual(written(github), ["2:failure"], name);
  }
});

test("only a scheduled or manual run looks back three days, once, and events look back twenty minutes", async () => {
  const day = 24 * 60 * 60_000;
  for (const [eventName, found] of [["schedule", true], ["workflow_dispatch", true], ["workflow_run", false]]) {
    const clock = serveClock();
    const at = (age) => new Date(clock.now() - age).toISOString();
    const settled = { defaultLabels: ["vouch:trusted"], contexts: [conventionsNode, greenGate()] };
    const old = graphNode({ number: 2, updatedAt: at(2 * day), ...settled });
    const github = fakeGithub({ sweepPages: [{ nodes: [old] }, { nodes: [old] }, { nodes: [old] }], pulls: { 2: old } });
    await gate.serve({ github, context: { ...finishedElsewhere, eventName }, core: null, ...clock });
    assert.deepEqual(written(github), found ? ["2:failure"] : [], eventName);
  }
});

test("a run stops at its limit while a PR still waits, and a pass that failed is tried again", async () => {
  const clock = serveClock();
  const stuck = graphNode({ number: 1, contexts: [conventionsNode, coderabbitNode, runningNode, waitingGate()] });
  let reads = 0;
  const github = fakeGithub({ queue: () => {
    reads += 1;
    if (reads === 2) throw new Error("Server Error");
    return [stuck];
  }, sweepPages: Array.from({ length: 80 }, () => ({ nodes: [] })), listPages: Array.from({ length: 5 }, () => []), pulls: { 1: stuck } });
  await gate.serve({ github, context: finishedElsewhere, core: null, ...clock });
  assert.deepEqual(writes(github), []);
  assert.equal(clock.minutes(), gate.PASS_LIMIT_MS / 60_000);
  const down = fakeGithub({ queue: () => { throw new Error("Server Error"); } });
  await assert.rejects(gate.serve({ github: down, context: finishedElsewhere, core: null, ...serveClock() }), /Server Error/);
});

test("the sweep reads a sweep row's rollup only when it belongs to the head", () => {
  assert.equal(gate.pullFromSweepNode(graphNode({ head: sha(1), oid: sha(2) })), null);
  assert.equal(gate.pullFromSweepNode(graphNode({ hasNextPage: true })), null);
  assert.equal(gate.pullFromSweepNode(graphNode()).complete, true);
});

test("one head the sweep can't hand off doesn't stop the rest, and the run still fails", async () => {
  const github = fakeGithub({ sweepPages: [{ nodes: [graphNode({ number: 1, labels: ["hold"] }), graphNode({ number: 2, labels: ["hold"] })] }] });
  const changed = [];
  const write = async (head) => {
    if (head === sha(1)) throw new Error("boom");
    changed.push(head);
  };
  await assert.rejects(gate.sweep(github, REPO, null, { write }), /#1: boom/);
  assert.deepEqual(changed, [sha(2)]);
});

test("the sweep stops at PRs quiet for days but still gates any with auto-merge on", async () => {
  const now = Date.parse("2026-11-30T12:00:00Z");
  const old = new Date(now - (gate.SWEEP_DAYS + 1) * 24 * 60 * 60 * 1000).toISOString();
  const github = fakeGithub({
    sweepPages: [{ more: true, nodes: [graphNode({ number: 1, labels: ["hold"], updatedAt: new Date(now).toISOString() }), graphNode({ number: 2, labels: ["hold"], updatedAt: old })] }],
    listPages: [[{ number: 1, headRefOid: sha(1), autoMergeRequest: { enabledAt: old } }, { number: 2, headRefOid: sha(2), autoMergeRequest: null }, { number: 6, headRefOid: sha(6), autoMergeRequest: { enabledAt: old } }, { number: 7, headRefOid: sha(7), autoMergeRequest: { enabledAt: old } }]],
    pulls: { 6: graphNode({ number: 6, labels: ["hold"], updatedAt: old }), 7: graphNode({ number: 7, updatedAt: old, contexts: [conventionsNode, coderabbitNode, greptileNode, gateNode("COMPLETED", "SUCCESS", "Ready to land")] }) },
  });
  const changed = [];
  await gate.sweep(github, REPO, null, { now, write: async (head) => { changed.push(head); } });
  assert.deepEqual(changed, [sha(1), sha(6)]);
});

test("a head waits until Vouch has labelled its author, and until the gate has read which issue it closes", () => {
  assert.match(evalGate({ contexts: green(), trusted: false }).reasons.join("\n"), /Vouch hasn't labelled/);
  assert.equal(evalGate({ contexts: green(), trusted: false }).state, "pending");
  const unread = evalGate({ contexts: green(), issue: null });
  assert.equal(unread.state, "pending");
  assert.match(unread.reasons.join("\n"), /Couldn't check which issue it closes/);
});

test("a manual run that skips a job never hides what that job said on the pull request", () => {
  const job = (event, conclusion, id) => run("Windows", "Windows Desktop (x64)", { event, conclusion, id, status: conclusion ? "COMPLETED" : "IN_PROGRESS" });
  const verdict = (...checks) => evalGate({ contexts: [...green(), ...checks] }).state;
  assert.equal(verdict(job("pull_request", "FAILURE", 10), job("workflow_dispatch", "SKIPPED", 20)), "failure");
  assert.equal(verdict(job("pull_request", "", 10), job("workflow_dispatch", "SKIPPED", 20)), "pending");
  assert.equal(verdict(job("pull_request", "SUCCESS", 10), job("workflow_dispatch", "SKIPPED", 20)), "success");
  assert.equal(verdict(job("pull_request", "FAILURE", 10), job("workflow_dispatch", "SUCCESS", 20)), "success");
  assert.equal(verdict(job("pull_request", "SKIPPED", 10), job("workflow_dispatch", "SKIPPED", 20)), "success");
  assert.equal(verdict(job("pull_request", "FAILURE", 10), job("pull_request", "SKIPPED", 20)), "success");
});

test("a skipped CI run never stands in for one that passed", () => {
  const verdict = evalGate({ contexts: [conventions({ conclusion: "SKIPPED" }), greptile()] });
  assert.equal(verdict.state, "failure");
  assert.match(verdict.reasons.join("\n"), /CI didn't run/);
});

test("a CI vouch gate that passed never stands in for the conventions it held back", () => {
  const vouchGate = (conclusion) => run("CI", gate.ANCHOR_VOUCH_JOB, { conclusion });
  const heldBack = [{ ...vouchGate("SUCCESS"), suiteId: 4001 }, conventions({ conclusion: "SKIPPED", suiteId: 4001 }), run("CI", "web (vault)", { conclusion: "SKIPPED", suiteId: 4001 }), greptile()];
  const unvouched = evalGate({ trusted: false, labels: ["vouch:unvouched"], contexts: heldBack });
  assert.equal(unvouched.state, "failure");
  assert.match(unvouched.reasons.join("\n"), /An unvouched author's PR lands only by a maintainer's hand/);
  assert.match(unvouched.reasons.join("\n"), /CI didn't run on this head/);
  const vouchedLater = evalGate({ contexts: heldBack });
  assert.equal(vouchedLater.state, "failure");
  assert.match(vouchedLater.reasons.join("\n"), /CI didn't run on this head/);
  const gateOnly = evalGate({ contexts: [vouchGate("SUCCESS"), greptile()] });
  assert.equal(gateOnly.state, "pending");
  assert.match(gateOnly.reasons.join("\n"), /CI hasn't started/);
  assert.deepEqual(evalGate({ contexts: [vouchGate("SKIPPED"), ...green()] }), { state: "success", reasons: [] });
  assert.deepEqual(evalGate({ contexts: [vouchGate("SUCCESS"), ...green()] }), { state: "success", reasons: [] });
});

test("the anchor's vouch job is the gate job ci.yml declares", () => {
  const jobs = YAML.parse(fs.readFileSync(path.join(WORKFLOWS, "ci.yml"), "utf8")).jobs;
  assert.ok(jobs[gate.ANCHOR_VOUCH_JOB], "ci.yml has the vouch gate job");
  assert.ok(jobs[gate.ANCHOR_VOUCH_JOB].steps.some((step) => String((step.with && step.with.script) || "").includes("vouch.gate(")));
  assert.equal(jobs[gate.ANCHOR_VOUCH_JOB].name, undefined, "the gate's check run is named by its job id");
  for (const [id, job] of Object.entries(jobs)) {
    if (id !== gate.ANCHOR_VOUCH_JOB) assert.notEqual(job.name || id, gate.ANCHOR_VOUCH_JOB, `${id} would be mistaken for the vouch gate`);
  }
});

test("a workflow that failed before any job ran fails the gate, and a startup failure points at its run and the two things that cause one", () => {
  const suites = [{ id: 77, status: "COMPLETED", conclusion: "STARTUP_FAILURE", app: "github-actions", workflow: "Vouch", event: "pull_request_target", hasRun: true, runId: 4242 }];
  const verdict = evalGate({ contexts: green(), suites });
  assert.equal(verdict.state, "failure");
  assert.match(verdict.reasons.join("\n"), /Vouch didn't start \(run 4242: a workflow file error or an Actions policy stops a run before its jobs\)/);
  const cancelled = evalGate({ contexts: green(), suites: [{ ...suites[0], conclusion: "CANCELLED" }] });
  assert.match(cancelled.reasons.join("\n"), /Vouch \(no jobs ran\)/);
  assert.equal(gate.normalizeSuite({ databaseId: 5, status: "COMPLETED", conclusion: "STARTUP_FAILURE", app: { slug: "github-actions" }, workflowRun: { databaseId: 4242, event: "pull_request", workflow: { name: "Mac" } } }).runId, 4242);
});

test("only the newest run of each workflow counts, so a job renamed in a re-run drops its old failure", () => {
  const old = run("Mac", "build (old name)", { id: 300, suiteId: 30, conclusion: "FAILURE" });
  const renamed = run("Mac", "build", { id: 400, suiteId: 40 });
  assert.equal(evalGate({ contexts: [...green(), old, renamed] }).state, "success");
  assert.equal(evalGate({ contexts: [...green(), old] }).state, "failure");
});

test("PRs sharing a head on different sweep pages are judged together", async () => {
  const github = fakeGithub({ sweepPages: [{ more: true, nodes: [graphNode({ number: 1, head: sha(9), contexts: [conventionsNode, coderabbitNode, greptileNode, gateNode("COMPLETED", "SUCCESS", "Ready to land")] })] }, { nodes: [graphNode({ number: 2, head: sha(9), labels: ["hold"] })] }] });
  const changed = [];
  await gate.sweep(github, REPO, null, { write: async (head) => { changed.push(head); } });
  assert.deepEqual(changed, [sha(9)]);
});

test("an edited description, title or base re-runs the gate, which checks the closing issue itself", () => {
  const land = fs.readFileSync(path.join(WORKFLOWS, "pr-gate.yml"), "utf8");
  for (const action of ["edited", "synchronize"]) assert.ok(YAML.parse(land).on.pull_request_target.types.includes(action));
  assert.ok(!fs.existsSync(path.join(WORKFLOWS, "linked-issue.yml")), "the gate replaced the Linked issue workflow");
});

test("a dispatched run gates the PRs the sweep named, so a fork PR the commit lookup misses is still found", async () => {
  const github = fakeGithub({ pulls: { 8: graphNode({ number: 8, head: sha(8), labels: ["hold"] }) } });
  await gate.run({ github, context: { repo: REPO, eventName: "workflow_dispatch", payload: {} }, core: null, sha: sha(8), numbers: "8" });
  assert.equal(writes(github)[0].params.head_sha, sha(8));
  assert.deepEqual(gate.parseNumbers("3,41"), [3, 41]);
  assert.deepEqual(gate.parseNumbers(""), []);
  for (const bad of ["3;4", "-1", "1,,2", "x"]) assert.throws(() => gate.parseNumbers(bad), undefined, bad);
});

test("a Land gate check is recognised whichever suite GitHub put it in", () => {
  const inSuite = run("CI", gate.GATE, { id: 900, status: "IN_PROGRESS", conclusion: "", title: "Waiting: x" });
  assert.equal(gate.latestGateRun([inSuite]).id, 900);
  assert.equal(evalGate({ contexts: [...green(), inSuite] }).state, "success");
});

test("a PR lands only after its author opts in with the land label, and hold still overrides", () => {
  const verdict = gate.evaluate({ contexts: green(), issue: LINKED, codex: CODEX_PASSED, labels: ["vouch:trusted"] });
  assert.equal(verdict.state, "failure");
  assert.match(verdict.reasons.join("\n"), /adds the `land` label/);
  assert.equal(gate.evaluate({ contexts: green(), issue: LINKED, visual: NOT_UI, uiSurface: NOT_UI, codex: CODEX_PASSED, labels: ["vouch:trusted", gate.LAND] }).state, "success");
  assert.equal(gate.evaluate({ contexts: green(), issue: LINKED, visual: NOT_UI, uiSurface: NOT_UI, codex: CODEX_PASSED, labels: ["vouch:trusted", gate.LAND, gate.HOLD] }).state, "failure");
  assert.ok(gate.LABEL_SPECS.some((spec) => spec.name === gate.LAND));
});

test("adding or removing the land label re-runs the gate", () => {
  const land = fs.readFileSync(path.join(WORKFLOWS, "pr-gate.yml"), "utf8");
  assert.ok(land.includes(`"${gate.LAND}"`));
});

test("the gate checks the closing issue itself on every run, so a description that dropped its Closes fails without a new push", async () => {
  const github = fakeGithub({ pulls: { 5: graphNode({ number: 5, body: "No reference any more", closing: [] }) } });
  await gate.gateHead(github, REPO, sha(5), [5], null);
  const [create] = writes(github);
  assert.equal(create.params.conclusion, "failure");
  assert.match(create.params.output.summary, /Closes no issue: open one first, then put `Closes #<issue>` in the PR description/);
});

test("the retired Linked issue workflow's old runs on a head, failed or never started, no longer hold the gate", async () => {
  const suites = [{ databaseId: 77, status: "COMPLETED", conclusion: "STARTUP_FAILURE", app: { slug: "github-actions" }, workflowRun: { databaseId: 4242, event: "pull_request_target", workflow: { name: "Linked issue" } } }];
  const failedCheck = { ...linkedNode, conclusion: "FAILURE" };
  const github = fakeGithub({ pulls: { 5: graphNode({ number: 5, contexts: [conventionsNode, coderabbitNode, greptileNode, failedCheck], suites }) } });
  await gate.gateHead(github, REPO, sha(5), [5], null);
  assert.equal(writes(github)[0].params.conclusion, "success");
  const other = [{ ...suites[0], workflowRun: { ...suites[0].workflowRun, workflow: { name: "Vouch" } } }];
  const blocked = fakeGithub({ pulls: { 5: graphNode({ number: 5, suites: other }) } });
  await gate.gateHead(blocked, REPO, sha(5), [5], null);
  assert.equal(writes(blocked)[0].params.conclusion, "failure");
  assert.match(writes(blocked)[0].params.output.summary, /Vouch didn't start \(run 4242/);
});

test("Dependabot's pull requests close no issue and still land, as they did when Linked issue skipped them", async () => {
  const bump = (author) => graphNode({ number: 5, body: "Bumps a dependency", closing: [], author });
  const github = fakeGithub({ pulls: { 5: bump({ __typename: "Bot", login: "dependabot" }) } });
  await gate.gateHead(github, REPO, sha(5), [5], null);
  assert.equal(writes(github)[0].params.conclusion, "success");
  for (const author of [{ __typename: "User", login: "dependabot" }, { __typename: "Bot", login: "other" }, null]) {
    const refused = fakeGithub({ pulls: { 5: bump(author) } });
    await gate.gateHead(refused, REPO, sha(5), [5], null);
    assert.equal(writes(refused)[0].params.conclusion, "failure", JSON.stringify(author));
  }
});

test("a closing reference to an issue in another repository doesn't count: the PR must close an issue here", async () => {
  const elsewhere = { number: 12, repository: { nameWithOwner: "else/where" } };
  const verdictFor = async (options) => {
    const github = fakeGithub({ pulls: { 5: graphNode({ number: 5, ...options }) }, issues: { 14: "Issue" } });
    await gate.gateHead(github, REPO, sha(5), [5], null);
    return writes(github)[0].params;
  };
  const foreign = await verdictFor({ closing: [elsewhere] });
  assert.equal(foreign.conclusion, "failure");
  assert.match(foreign.output.summary, /Closes no issue here: GitHub counts 1 closing issue\(s\), none of them an issue the gate can read in this repository/);
  assert.equal((await verdictFor({ closing: [elsewhere, { number: 9 }] })).conclusion, "failure", "a reference with no repository isn't taken as local");
  assert.equal((await verdictFor({ closing: [elsewhere, 14] })).conclusion, "success");
  assert.equal((await verdictFor({ closing: [elsewhere], base: "stack/a", body: "Closes #14" })).conclusion, "success", "a stacked PR still falls back to its description");
  assert.equal((await verdictFor({ closing: [elsewhere], base: "stack/a", body: "Closes else/where#12" })).conclusion, "failure");
});

test("a head whose pull request can't be read goes pending, so an old green never outlives a failed read, and the run fails", async () => {
  const error = Object.assign(new Error("Server Error"), { status: 502 });
  const github = fakeGithub({ pulls: { 5: graphNode({ number: 5 }) }, pullError: error });
  await assert.rejects(gate.gateHead(github, REPO, sha(5), [5], null), (failure) => failure === error);
  assert.equal(writes(github).length, 1);
  assert.equal(writes(github)[0].params.status, "in_progress");
  assert.equal(writes(github)[0].params.head_sha, sha(5));
  assert.match(writes(github)[0].params.output.summary, /Couldn't read this head's pull requests: Server Error/);
  const partial = fakeGithub({ pulls: { 5: graphNode({ number: 5, head: sha(7) }) } });
  await assert.rejects(gate.gateHead(partial, REPO, sha(7), [5, 6], null), /#6 couldn't be read/);
  assert.equal(writes(partial)[0].params.status, "in_progress");
  const found = fakeGithub({ search: { [sha(8)]: [8] }, pullError: error });
  await assert.rejects(gate.gateHead(found, REPO, sha(8), [], null), (failure) => failure === error);
  assert.equal(writes(found)[0].params.status, "in_progress");
  const unknown = fakeGithub({ pullError: error });
  unknown.graphql = async () => {
    throw error;
  };
  await assert.rejects(gate.gateHead(unknown, REPO, sha(9), [], null), (failure) => failure === error);
  assert.deepEqual(writes(unknown), [], "a head no pull request is known for gets no check");
});

test("a queued PR the sweep can't read is handed to its own run anyway, which marks the head pending, so its old green doesn't stand sweep after sweep", async () => {
  const now = Date.parse("2026-11-30T12:00:00Z");
  const old = new Date(now - (gate.SWEEP_DAYS + 1) * 24 * 60 * 60 * 1000).toISOString();
  const github = fakeGithub({ sweepPages: [{ nodes: [] }], listPages: [[{ number: 6, headRefOid: sha(6), autoMergeRequest: { enabledAt: old } }]], pullError: Object.assign(new Error("Server Error"), { status: 502 }) });
  const changed = [];
  await gate.sweep(github, REPO, null, { now, write: async (head, numbers) => { changed.push([head, numbers]); } });
  assert.deepEqual(changed, [[sha(6), [6]]]);
});

test("a verdict is confirmed only once the Land gate wrote success on the head, so nothing reports a head greener than its check", () => {
  const ready = { state: "success", reasons: [] };
  assert.equal(gate.confirmedVerdict(ready, [run("", gate.GATE)]).state, "success");
  for (const contexts of [[], [run("", gate.GATE, { status: "IN_PROGRESS", conclusion: "" })], [run("", gate.GATE, { conclusion: "FAILURE" })], [run("", gate.GATE, { id: 1 }), run("", gate.GATE, { id: 2, status: "IN_PROGRESS", conclusion: "" })]]) {
    assert.deepEqual(gate.confirmedVerdict(ready, contexts), { state: "pending", reasons: [gate.GATE_UNCONFIRMED] });
  }
  const failed = { state: "failure", reasons: ["On hold"] };
  assert.equal(gate.confirmedVerdict(failed, []), failed);
});

test("only the retired workflow's own runs are ignored: the same name on another event still blocks", () => {
  const renamed = run("Linked issue", "tests", { conclusion: "FAILURE" });
  assert.equal(evalGate({ contexts: [...green(), renamed] }).state, "failure");
  const suite = { id: 78, runId: 9, status: "COMPLETED", conclusion: "STARTUP_FAILURE", app: "github-actions", workflow: "Linked issue", hasRun: true };
  assert.equal(evalGate({ contexts: green(), suites: [{ ...suite, event: "pull_request" }] }).state, "failure");
  assert.equal(evalGate({ contexts: green(), suites: [{ ...suite, event: "pull_request_target" }] }).state, "success");
  assert.equal(evalGate({ contexts: [...green(), run("Linked issue", "linked-issue", { conclusion: "FAILURE", event: "pull_request_target" })] }).state, "success");
});

test("a stacked PR's own Closes references count only when they name an issue here, not a pull request or a missing number", async () => {
  const stacked = (body) => graphNode({ number: 5, base: "stack/a", closing: [], body });
  const verdictFor = async (body, options = {}) => {
    const github = fakeGithub({ pulls: { 5: stacked(body) }, issues: { 12: "Issue", 13: "PullRequest" }, ...options });
    await gate.gateHead(github, REPO, sha(5), [5], null);
    return writes(github)[0].params;
  };
  assert.equal((await verdictFor("Fixes: #14\nCloses #12")).conclusion, "success");
  const refused = await verdictFor("Closes #13, resolves #14");
  assert.equal(refused.conclusion, "failure");
  assert.match(refused.output.summary, /based on `stack\/a`, where GitHub links none.*#13 is a pull request.*#14 doesn't exist/s);
  assert.equal((await verdictFor("refs #12, closes#12")).conclusion, "failure");
  const vouch = require("../vouch/vouch.cjs");
  for (const body of ["Closes #12, fixes: #3\nResolved #12\nFIXED #40", "prefixes #5 and closes#6 and refs #7 and fix\n#8"]) assert.deepEqual(gate.closingIssueNumbers(body), vouch.closingIssueNumbers(body));
  const unread = await verdictFor("Closes #12", { issueError: Object.assign(new Error("Server Error"), { status: 502 }) });
  assert.equal(unread.status, "in_progress");
  assert.match(unread.output.summary, /Couldn't check which issue it closes: Server Error/);
  const untyped = await verdictFor("Closes #12", { issues: { 12: "Unknown" } });
  assert.equal(untyped.status, "in_progress");
  assert.match(untyped.output.summary, /Couldn't check which issue it closes/);
});

test("closing references GitHub counts but the gate can't read never pass, and a long list of references is read in one query", async () => {
  const hidden = fakeGithub({ pulls: { 5: graphNode({ number: 5, closing: [], closingTotal: 2 }) } });
  await gate.gateHead(hidden, REPO, sha(5), [5], null);
  assert.equal(writes(hidden)[0].params.conclusion, "failure");
  assert.match(writes(hidden)[0].params.output.summary, /GitHub counts 2 closing issue\(s\), none of them an issue the gate can read in this repository/);
  assert.match(gate.ISSUE_FIELDS, /closingIssuesReferences\(first: 100\)/);
  const stacked = (number) => graphNode({ number, head: sha(7), base: "stack/a", closing: [], body: number === 6 ? "Docs only" : "Closes #12" });
  const github = fakeGithub({ pulls: { 5: stacked(5), 6: stacked(6) }, issues: { 12: "Issue" } });
  await gate.gateHead(github, REPO, sha(7), [5, 6], null);
  assert.equal(writes(github)[0].params.conclusion, "failure");
  assert.match(writes(github)[0].params.output.summary, /#6: Closes no issue/);
  assert.doesNotMatch(writes(github)[0].params.output.summary, /#5: Closes no issue/);
  const references = (count) => Array.from({ length: count }, (_, index) => `Closes #${100 + index}`).join("\n");
  const last = fakeGithub({ pulls: { 5: graphNode({ number: 5, base: "stack/a", closing: [], body: references(25) }) }, issues: { 124: "Issue" } });
  await gate.gateHead(last, REPO, sha(5), [5], null);
  assert.equal(writes(last)[0].params.conclusion, "success", "an issue named after twenty references that aren't issues still counts");
  const capped = fakeGithub({ pulls: { 5: graphNode({ number: 5, base: "stack/a", closing: [], body: references(105) }) } });
  await gate.gateHead(capped, REPO, sha(5), [5], null);
  assert.equal(writes(capped)[0].params.conclusion, "failure");
  assert.match(writes(capped)[0].params.output.summary, /it names 105 and only the 100 lowest-numbered were checked/);
  assert.equal(capped.calls.filter((call) => call.kind === "graphql" && call.query.includes("issueOrPullRequest")).length, 1);
});

test("the sweep judges a stacked PR's closing references the way its own run does, so it doesn't re-dispatch an unchanged head", async () => {
  const done = graphNode({ number: 5, base: "stack/a", closing: [], body: "Closes #12", contexts: [conventionsNode, coderabbitNode, greptileNode, gateNode("COMPLETED", "SUCCESS", "Ready to land")] });
  const github = fakeGithub({ sweepPages: [{ nodes: [done] }], issues: { 12: "Issue" } });
  const changed = [];
  await gate.sweep(github, REPO, null, { write: async (head) => { changed.push(head); } });
  assert.deepEqual(changed, []);
});

test("checking the closing issue costs a PR into the default branch no extra query", async () => {
  const github = fakeGithub({ pulls: { 5: graphNode({ number: 5, labels: ["hold"] }) } });
  await gate.gateHead(github, REPO, sha(5), [5], null);
  assert.equal(github.calls.filter((call) => call.kind === "graphql" && call.query.includes("pullRequest(number")).length, 1);
  assert.equal(github.calls.filter((call) => call.kind === "graphql" && call.query.includes("issueOrPullRequest")).length, 0);
});

const PRIVILEGED_TRIGGERS = ["pull_request_target", "workflow_run", "issue_comment", "issues", "check_run", "check_suite", "pull_request_review", "pull_request_review_comment", "discussion", "discussion_comment", "status", "watch", "fork", "gollum"];
const REVIEWED_RUNNERS = ["ubuntu-24.04"];
const isPrivileged = (doc) => triggersOf(doc).some((trigger) => PRIVILEGED_TRIGGERS.includes(trigger));
const ACTION_PINS = {
  "actions/checkout": "3d3c42e5aac5ba805825da76410c181273ba90b1",
  "actions/github-script": "3a2844b7e9c422d3c10d287c895573f7108da1b3",
  "actions/create-github-app-token": "acaece7d8da19e4b5d04e168913c70a76932682e",
  "mitchellh/vouch/action/manage-by-issue": "d66fa29a64600490892131ad87597c30c91fcac4",
};
const DEFAULT_BRANCH_REF = "${{ github.event.repository.default_branch }}";
const metadataScript = (name, file, method, args = "") =>
  `const ${name} = require(\`\${process.env.GITHUB_WORKSPACE}/.github/${file}.cjs\`);\nawait ${name}.${method}({ github, context, core${args} });`;
const LAND_INPUTS = { LAND_SHA: "${{ inputs.sha }}", LAND_NUMBERS: "${{ inputs.numbers }}" };
const VOUCH_MANAGE_INPUTS = { "issue-id": "${{ github.event.issue.number }}", "comment-id": "${{ github.event.comment.id }}", "vouched-file": ".github/VOUCHED.td" };
const VOUCH_MANAGE_ENV = { GITHUB_TOKEN: "${{ secrets.GITHUB_TOKEN }}" };
const METADATA_SCRIPTS = {
  "pr-gate.yml": {
    evaluate: [[metadataScript("gate", "land/gate", "runWhenAllowed")]],
    sweep: [[metadataScript("gate", "land/gate", "serve", ", sha: process.env.LAND_SHA, numbers: process.env.LAND_NUMBERS"), LAND_INPUTS]],
    labels: [[metadataScript("gate", "land/gate", "labels")]],
    nudge: [[metadataScript("nudge", "land/nudge", "run", ", boardGeneratedAt: process.env.BOARD_GENERATED_AT"), { BOARD_GENERATED_AT: "${{ steps.board.outputs.generated_at }}" }]],
    verify: [[metadataScript("tables", "land/engine-tables", "run")]],
    cla: [[metadataScript("cla", "cla/cla", "run")]], "cla-comment": [[metadataScript("cla", "cla/cla", "run")]],
    stale: [[metadataScript("stale", "stale/stale", "run")]],
    vouch: [[metadataScript("vouch", "vouch/vouch", "run")]],
    manage: [[metadataScript("vouch", "vouch/vouch", "listChanged")]],
    engine: [[metadataScript("engine", "vouch/engine", "engineCommand")]],
    store: [
      [metadataScript("engine", "vouch/engine", "engineStoreTarget")],
      [metadataScript("engine", "vouch/engine", "engineStoredComment"), { PR: "${{ steps.who.outputs.pr }}", STORED: "${{ runner.temp }}/store/stored.json" }],
    ],
  },
};
const ENGINE_TOKEN_INPUTS = {
  "app-id": "${{ vars.ENGINE_CI_APP_ID }}",
  "private-key": "${{ secrets.ENGINE_CI_APP_KEY }}",
  owner: "${{ github.repository_owner }}",
  repositories: "${{ vars.ENGINES_REPO_NAME || 'engines' }}",
  "permission-contents": "write",
};
const ENGINE_STORE_RUN = 'engine/scripts/ci/store-pr-engines.sh --run "$RUN_ID" --attempt "$ATTEMPT" --pr "$PR" --head "$HEAD" --engines "$ENGINES" --work "$RUNNER_TEMP/store"';
const NUDGE_BOARD_RUN = [
  'dir="$RUNNER_TEMP/pr-board"',
  'git -c init.defaultBranch=board init -q "$dir"',
  'generated_at=""',
  'if GIT_TERMINAL_PROMPT=0 timeout 60 git -C "$dir" -c credential.helper= fetch -q --depth=1 --no-tags "$GITHUB_SERVER_URL/$GITHUB_REPOSITORY" refs/heads/pr-board; then',
  '  generated_at=$(git -C "$dir" show FETCH_HEAD:board.json | jq -n -r \'input | .generatedAt | strings | select(test("^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}[0-9TZ:.+-]{0,20}$"))\' 2>/dev/null) || generated_at=""',
  "fi",
  'echo "generated_at=$generated_at" >> "$GITHUB_OUTPUT"',
  "",
].join("\n");
const STEP_KEYS = ["id", "name", "if", "env", "uses", "with", "run"];
const hasOnlyKeys = (value, allowed) => Object.keys(value || {}).every((key) => allowed.includes(key));
const matchesInputs = (value, expected) => hasOnlyKeys(value, Object.keys(expected)) && Object.entries(expected).every(([key, val]) => value?.[key] === val);

function triggersOf(doc) {
  const on = doc.on;
  if (typeof on === "string") return [on];
  if (Array.isArray(on)) return on;
  return Object.keys(on || {});
}

function privilegeProblems(file, doc) {
  const problems = [];
  const flag = (job, what) => problems.push(`${file} ${job}: ${what}`);
  const explicit = (permissions) => permissions && typeof permissions === "object" && !Array.isArray(permissions) && Object.values(permissions).every((level) => ["read", "write", "none"].includes(level));
  if (!explicit(doc.permissions)) flag("(workflow)", `top-level permissions ${JSON.stringify(doc.permissions)} aren't an explicit list`);
  if (doc.env || doc.defaults) flag("(workflow)", "changes the execution environment");
  for (const [name, job] of Object.entries(doc.jobs || {})) {
    if (job.uses) {
      flag(name, "calls a reusable workflow, which this check can't see into");
      continue;
    }
    if (job.permissions !== undefined && !explicit(job.permissions)) flag(name, `permissions ${JSON.stringify(job.permissions)} aren't an explicit list`);
    if (job.container || job.services || job.defaults || job.env || job.strategy || !REVIEWED_RUNNERS.includes(job["runs-on"])) flag(name, "changes the execution environment");
    const engineStore = file === "pr-gate.yml" && name === "store";
    const vouchManage = file === "pr-gate.yml" && name === "manage";
    const landNudge = file === "pr-gate.yml" && name === "nudge";
    let trustedCheckout = false;
    for (const [index, step] of (job.steps || []).entries()) {
      const label = step.name || step.id || `step ${index + 1}`;
      if (!hasOnlyKeys(step, STEP_KEYS)) flag(name, `${label} changes how the step executes`);
      if (step.run !== undefined) {
        if (landNudge && trustedCheckout && step.id === "board" && step.run === NUDGE_BOARD_RUN && hasOnlyKeys(step, ["id", "name", "run"])) continue;
        const storeEnv = ["GH_TOKEN", "ENGINES_TOKEN", "AGE_IDENTITY", "RUN_ID", "ATTEMPT", "PR", "HEAD", "ENGINES"];
        if (!engineStore || !trustedCheckout || step.run !== ENGINE_STORE_RUN || !hasOnlyKeys(step.env, storeEnv) || step.uses || step.with) flag(name, `${label} runs an unreviewed shell command`);
        continue;
      }
      const [action] = String(step.uses).split("@");
      if (!Object.hasOwn(ACTION_PINS, action) || step.uses !== `${action}@${ACTION_PINS[action]}`) flag(name, `${label} doesn't use a reviewed action pin`);
      const inputs = step.with || {};
      if (action === "actions/checkout") {
        const paths = String(inputs["sparse-checkout"] || "").trim();
        const forListWriter = vouchManage && hasOnlyKeys(inputs, ["ref"]);
        const withoutCredentials = inputs["persist-credentials"] === false && hasOnlyKeys(inputs, ["ref", "persist-credentials", "sparse-checkout"]) &&
          ([".github", ".github/land"].includes(paths) || (engineStore && paths === ".github\nengine/scripts/ci"));
        trustedCheckout = !step.if && !step.env && inputs.ref === DEFAULT_BRANCH_REF && (forListWriter || withoutCredentials);
        if (!trustedCheckout) flag(name, `${label} doesn't check out the default branch with reviewed inputs`);
      }
      if (action === "actions/github-script") {
        const scripts = METADATA_SCRIPTS[file]?.[name] || [];
        const reviewed = scripts.some(([script, env = {}]) => String(inputs.script || "").trim() === script && matchesInputs(step.env, env));
        const allowed = ["script", "retries", "retry-exempt-status-codes"];
        if (!trustedCheckout || !reviewed || !hasOnlyKeys(inputs, allowed)) flag(name, `${label} doesn't call a checked-out metadata entry point with reviewed inputs`);
      }
      if (action === "actions/create-github-app-token") {
        const reviewed = engineStore && step.id === "token" && step.if === "steps.who.outputs.store == 'true'" && matchesInputs(inputs, ENGINE_TOKEN_INPUTS);
        if (!reviewed || !trustedCheckout || step.env) flag(name, `${label} requests an App token outside the reviewed scope`);
      }
      if (action === "mitchellh/vouch/action/manage-by-issue") {
        const reviewed = vouchManage && !step.if && matchesInputs(inputs, VOUCH_MANAGE_INPUTS) && matchesInputs(step.env, VOUCH_MANAGE_ENV);
        if (!reviewed || !trustedCheckout) flag(name, `${label} runs the list writer outside its reviewed job and inputs`);
      }
    }
  }
  return problems;
}

test("every job an event from a pull request, comment, issue, check or another run can start runs only default-branch code, through pinned allowed actions, with declared permissions", () => {
  const workflows = fs
    .readdirSync(WORKFLOWS)
    .filter((name) => /\.ya?ml$/.test(name))
    .map((file) => ({ file, doc: YAML.parse(fs.readFileSync(path.join(WORKFLOWS, file), "utf8")) }))
    .filter(({ doc }) => isPrivileged(doc));
  assert.deepEqual(workflows.map(({ file }) => file), ["pr-gate.yml"]);
  assert.deepEqual(workflows.flatMap(({ file, doc }) => privilegeProblems(file, doc)), []);
  const vouchRules = { contents: "read", issues: "write", "pull-requests": "write", actions: "write", statuses: "write", checks: "read" };
  const permissions = {
    "pr-gate.yml": {
      evaluate: { checks: "write", issues: "read", "pull-requests": "read", statuses: "read", contents: "read" },
      sweep: { checks: "write", issues: "read", "pull-requests": "read", statuses: "read", contents: "read" },
      labels: { issues: "write", contents: "read" },
      nudge: { actions: "write", contents: "read" },
      verify: { contents: "read", "pull-requests": "write" },
      cla: { contents: "write", "pull-requests": "write" }, "cla-comment": { actions: "write", contents: "write", "pull-requests": "write" },
      stale: { contents: "read", issues: "write", "pull-requests": "write" },
      vouch: vouchRules,
      manage: { ...vouchRules, contents: "write" },
      engine: { contents: "read", issues: "write", "pull-requests": "write", actions: "write", statuses: "write" },
      store: { contents: "read", actions: "write", "pull-requests": "write", statuses: "read" },
    },
  };
  for (const { file, doc } of workflows) {
    const effective = Object.fromEntries(Object.entries(doc.jobs).map(([name, job]) => [name, job.permissions || doc.permissions]));
    assert.deepEqual(effective, permissions[file], file);
  }
});

test("the privilege check catches a head checkout, an unpinned or unknown action, a module from the PR, a downloaded artifact and undeclared permissions", () => {
  const job = (steps, extra = {}) => ({ "runs-on": "ubuntu-24.04", permissions: { contents: "read" }, steps, ...extra });
  const checkout = (inputs = {}) => ({ uses: "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1", with: { ref: DEFAULT_BRANCH_REF, "persist-credentials": false, "sparse-checkout": ".github", ...inputs } });
  const script = (text) => ({ uses: "actions/github-script@3a2844b7e9c422d3c10d287c895573f7108da1b3", with: { script: text } });
  const call = script("const gate = require(`${process.env.GITHUB_WORKSPACE}/.github/land/gate.cjs`);\nawait gate.labels({ github, context, core });");
  const doc = {
    permissions: {},
    jobs: {
      ok: job([checkout(), call]),
      head: job([checkout({ ref: "${{ github.event.pull_request.head.sha }}" })]),
      unsafe: job([checkout({ "allow-unsafe-pr-checkout": true })]),
      unpinned: job([{ uses: "actions/checkout@v4", with: { ref: DEFAULT_BRANCH_REF, "persist-credentials": false } }]),
      newPin: job([{ ...checkout(), uses: `actions/checkout@${"1".repeat(40)}` }]),
      unknown: job([checkout(), { uses: "someone/action@3d3c42e5aac5ba805825da76410c181273ba90b1" }]),
      module: job([checkout(), script(call.with.script.replace("/.github/", "/pr/"))]),
      early: job([call, checkout()]),
      skipped: job([{ ...checkout(), if: "false" }, call]),
      env: job([checkout(), { ...call, env: { NODE_OPTIONS: "--require /tmp/code" } }]),
      artifact: job([checkout(), { run: "gh run download \"$RUN\"" }]),
      injected: job([checkout(), { run: "echo ${{ github.event.pull_request.title }}" }]),
      broad: job([checkout()], { permissions: "write-all" }),
      runner: job([checkout(), call], { "runs-on": "self-hosted" }),
      labels: job([checkout(), call], { "runs-on": ["self-hosted", "ubuntu-24.04"] }),
      paid: job([checkout(), call], { "runs-on": "blacksmith-4vcpu-ubuntu-2404" }),
    },
  };
  const flagged = new Set(Object.entries(doc.jobs).filter(([, job]) => privilegeProblems("pr-gate.yml", { permissions: doc.permissions, jobs: { labels: job } }).length).map(([name]) => name));
  assert.deepEqual([...flagged].sort(), ["artifact", "broad", "early", "env", "head", "injected", "labels", "module", "newPin", "paid", "runner", "skipped", "unknown", "unpinned", "unsafe"]);
  for (const trigger of ["pull_request_target", "discussion", "issues", "fork"]) assert.ok(isPrivileged({ on: { [trigger]: {} } }) && isPrivileged({ on: [trigger] }) && isPrivileged({ on: trigger }), trigger);
  assert.ok(!isPrivileged({ on: { pull_request: {}, push: {} } }));
  assert.match(privilegeProblems("x.yml", { permissions: "read-all", jobs: {} }).join("\n"), /top-level permissions/);
  const land = YAML.parse(fs.readFileSync(path.join(WORKFLOWS, "pr-gate.yml"), "utf8"));
  for (const [name, entry] of [["evaluate", "gate.runWhenAllowed("], ["sweep", "gate.serve("]]) {
    const step = land.jobs[name].steps[1];
    const original = step.with.script;
    for (const replacement of [original.replace("/land/gate.cjs", "/cla/cla.cjs"), original.replace(entry, "gate.sweep(")]) {
      assert.notEqual(replacement, original);
      step.with.script = replacement;
      assert.match(privilegeProblems("pr-gate.yml", land).join("\n"), new RegExp(`${name}.*reviewed inputs`));
    }
  }
  for (const inputs of [{ "permission-contents": "read", "permission-actions": "write" }, { repositories: "ardia" }]) {
    const store = YAML.parse(fs.readFileSync(path.join(WORKFLOWS, "pr-gate.yml"), "utf8"));
    Object.assign(store.jobs.store.steps.find(({ id }) => id === "token").with, inputs);
    assert.match(privilegeProblems("pr-gate.yml", store).join("\n"), /App token.*scope/);
  }
  for (const change of [(step) => (step.with["vouched-file"] = "other.td"), (step) => (step.uses = `mitchellh/vouch/action/manage-by-issue@${"1".repeat(40)}`)]) {
    const manage = YAML.parse(fs.readFileSync(path.join(WORKFLOWS, "pr-gate.yml"), "utf8"));
    change(manage.jobs.manage.steps.find(({ id }) => id === "manage"));
    assert.notDeepEqual(privilegeProblems("pr-gate.yml", manage), []);
  }
  for (const change of [(step) => (step.run = step.run.replace("refs/heads/pr-board", "refs/pull/1/head")), (step) => (step.env = { BOARD: "${{ github.event.pull_request.title }}" }), (step) => (step.id = "age")]) {
    const changed = YAML.parse(fs.readFileSync(path.join(WORKFLOWS, "pr-gate.yml"), "utf8"));
    change(changed.jobs.nudge.steps.find(({ run }) => run));
    assert.match(privilegeProblems("pr-gate.yml", changed).join("\n"), /nudge.*unreviewed shell command/);
  }
  const boardStep = YAML.parse(fs.readFileSync(path.join(WORKFLOWS, "pr-gate.yml"), "utf8")).jobs.nudge.steps.find(({ id }) => id === "board");
  assert.match(privilegeProblems("pr-gate.yml", { permissions: {}, jobs: { labels: { "runs-on": "ubuntu-24.04", steps: [boardStep] } } }).join("\n"), /labels.*unreviewed shell command/);
  const moved = YAML.parse(fs.readFileSync(path.join(WORKFLOWS, "pr-gate.yml"), "utf8"));
  assert.match(privilegeProblems("pr-gate.yml", { permissions: {}, jobs: { labels: moved.jobs.manage } }).join("\n"), /list writer outside/);
});

const UI_FILE = "crates/ui/src/sidebar/row.rs";
const MEDIA = "https://raw.githubusercontent.com/ardia-browser/ardia/media/6859-sidebar";
const ATTACHMENT = "https://github.com/user-attachments/assets/1f0c2d3e-4a5b-6c7d-8e9f-0a1b2c3d4e5f";
const SHOT = "https://github.com/user-attachments/assets/2a3b4c5d-6e7f-4a8b-9c0d-1e2f3a4b5c6d";
const PRIVATE_VIDEO = "https://private-user-images.githubusercontent.com/134207149/730668263-c2394990-5d7d-4994-9d8f-5cd93fbe113b.mp4?jwt=tok";
const PRIVATE_PNG_A = "https://private-user-images.githubusercontent.com/61931072/1-a.png?jwt=tok1";
const PRIVATE_PNG_B = "https://private-user-images.githubusercontent.com/61931072/2-b.png?jwt=tok2";
const uiPull = ({ body = "Closes #12", bodyHTML = `<p>${body}</p>`, files = [UI_FILE], labels = [], author, repoName = "ardia-browser/ardia", uiSurface = { state: "clean" } } = {}) => ({ ...gate.toPull(graphNode({ body, bodyHTML, files, labels, author, repoName }), [conventionsNode, coderabbitNode, greptileNode].map(gate.normalizeContext), true), uiSurface });
const verdictOf = (pull) => gate.evaluate(pull);

test("a UI PR with no screenshot or video in its description fails the gate and says what to add", () => {
  for (const bodyHTML of ["<p>Closes #12</p><h2>Verification (screenshots and videos)</h2>", "<p>Closes #12</p><p>Verified by hand, before and after look right.</p>"]) {
    const verdict = verdictOf(uiPull({ bodyHTML }));
    assert.equal(verdict.state, "failure", bodyHTML);
    const [reason] = verdict.reasons;
    assert.match(reason, /^Missing before\/after visual proof for UI changes \(attach a before\/after video or screenshots in the PR body\)/);
    assert.doesNotMatch(reason, /waive/i);
    assert.match(reason, /crates\/ui\/src\/sidebar\/row\.rs/);
    assert.match(gate.gateTitle(verdict), /^Blocked: Missing before\/after visual proof for UI changes/);
  }
});

test("a UI PR with a before/after video passes, whether GitHub hosts it or the media branch does", () => {
  const htmls = [
    `<p>Closes #12</p><p><a href="${ATTACHMENT}">${ATTACHMENT}</a></p>`,
    `<p>Closes #12</p><video src="${PRIVATE_VIDEO}" controls="controls"></video>`,
    `<p>Closes #12</p><video src="${ATTACHMENT}" controls></video>`,
    `<p>Closes #12</p><video controls><source src="${ATTACHMENT}" type="video/mp4"></video>`,
    `<p>Closes #12</p><p><a href="${MEDIA}/before-after.mp4">Before/after video</a></p>`,
    `<p>Closes #12</p><p><a href="${MEDIA}/sidebar.mov">recording</a></p>`,
    `<p>Closes #12</p><video src="${MEDIA}/sidebar.webm"></video>`,
    `<p>Closes #12</p><img alt="drag" src="https://user-images.githubusercontent.com/1/2/drag.gif">`,
    `<p>Closes #12</p><p><a href="https://github.com/ardia-browser/ardia/assets/123456/1f0c2d3e-4a5b-6c7d-8e9f-0a1b2c3d4e5f">clip</a></p>`,
    `<!-- proof --><video src="${MEDIA}/sidebar.mp4"></video>`,
  ];
  for (const bodyHTML of htmls) {
    assert.equal(gate.visualProof(bodyHTML, "ardia-browser/ardia"), "shown", bodyHTML);
    assert.equal(verdictOf(uiPull({ bodyHTML })).state, "success", bodyHTML);
  }
});

test("a UI PR with before and after screenshots passes", () => {
  const htmls = [
    `<p>Closes #12</p><table><tr><td><a href="${MEDIA}/before.png"><img src="${MEDIA}/before.png" alt="before"></a></td><td><a href="${MEDIA}/after.png"><img src="${MEDIA}/after.png" alt="after"></a></td></tr></table>`,
    `<p>Closes #12</p><img src="${MEDIA}/light.png" width="400"><img src="${MEDIA}/dark.jpeg" width="400">`,
    `<p>Closes #12</p><p>Before and after, side by side: <img alt="compare" src="${MEDIA}/compare.webp"></p>`,
    `<p>Closes #12</p><p><img alt="Before and after" src="${MEDIA}/compare.png"></p>`,
    `<p>Closes #12</p><p><a href="${PRIVATE_PNG_A}"><img src="${PRIVATE_PNG_A}" alt="before"></a> <a href="${PRIVATE_PNG_B}"><img src="${PRIVATE_PNG_B}" alt="after"></a></p>`,
    `<p>Closes #12</p><p><a href="${MEDIA}/before(1).png">before</a> <a href="${MEDIA}/after(1).png">after</a></p>`,
    `<p>Closes #12</p><p><a href="${MEDIA}/before%281%29.png">before</a> <a href="${MEDIA}/after%281%29.png">after</a></p>`,
    `<p>Closes #12</p><img src="https://camo.githubusercontent.com/abc/hex" data-canonical-src="${MEDIA}/before.png"><img src="https://camo.githubusercontent.com/def/hex" data-canonical-src="${MEDIA}/after.png">`,
  ];
  for (const bodyHTML of htmls) assert.equal(verdictOf(uiPull({ bodyHTML })).state, "success", bodyHTML);
  assert.equal(gate.visualProof(`<img src="${MEDIA}/shot(1).png"><img src="${MEDIA}/shot%281%29.png">`, "ardia-browser/ardia"), "single");
  assert.equal(gate.visualProof(`<a href="${MEDIA}/shot.png#before">${MEDIA}/shot.png#before</a> <a href="${MEDIA}/shot.png#after">${MEDIA}/shot.png#after</a>`, "ardia-browser/ardia"), "single");
  assert.equal(gate.visualProof(`<img src="${MEDIA}/shot.png?a=1"><img src="${MEDIA}/shot.png?a=2">`, "ardia-browser/ardia"), "single");
});

test("a UI PR with one screenshot and no before/after fails, asking for the other side", () => {
  const verdict = verdictOf(uiPull({ bodyHTML: `<p>Closes #12</p><img alt="new menu" src="${MEDIA}/menu.png">` }));
  assert.equal(verdict.state, "failure");
  assert.match(verdict.reasons[0], /^Only one screenshot for UI changes: show before and after/);
  assert.doesNotMatch(verdict.reasons[0], /waive/i);
  assert.equal(gate.visualProof(`<a href="${MEDIA}/menu.png"><img alt="shot" src="${MEDIA}/menu.png"></a>`, "ardia-browser/ardia"), "single");
});

test("no label waives visual proof: a UI PR without before/after media fails whatever labels it carries", () => {
  const labels = ["visual-proof-waived", "greptile-waived", "vouch:trusted", "land"];
  for (const bodyHTML of ["<p>Closes #12</p>", `<p>Closes #12</p><img alt="one" src="${MEDIA}/one.png">`]) {
    const verdict = verdictOf(uiPull({ bodyHTML, labels }));
    assert.equal(verdict.state, "failure", bodyHTML);
    assert.match(verdict.reasons[0], /^(?:Missing before\/after visual proof|Only one screenshot) for UI changes/, bodyHTML);
  }
  assert.equal(evalGate({ contexts: green(), visual: null, labels }).state, "pending");
  assert.equal(evalGate({ contexts: green(), visual: { state: "waived" }, labels }).state, "failure");
  assert.equal(gate.VISUAL_PROOF_WAIVED, undefined);
  assert.ok(gate.LABEL_SPECS.every((spec) => !/visual|proof|screenshot|video/i.test(`${spec.name} ${spec.description}`)));
  const land = fs.readFileSync(path.join(WORKFLOWS, "pr-gate.yml"), "utf8");
  assert.ok(!land.includes("visual-proof-waived"));
});

test("media hidden in comments, pre/code blocks, picture sources, badges and page links never count as proof", () => {
  const htmls = [
    `<p>Closes #12</p><!-- <video src="${MEDIA}/a.mp4"></video> -->`,
    `<p>Closes #12</p><pre><code><a href="${MEDIA}/a.png">a</a><a href="${MEDIA}/b.png">b</a></code></pre>`,
    `<p>Closes #12</p><p>See <code><a href="${MEDIA}/a.mov">a.mov</a></code> and <code>&lt;video&gt;</code></p>`,
    `<p>Closes #12</p><picture><source srcset="${MEDIA}/a.mp4"><img src="https://camo.githubusercontent.com/x/y" data-canonical-src="https://img.shields.io/badge/ci-green.svg"></picture>`,
    `<p>Closes #12</p><a href="https://github.com/ardia-browser/ardia/pull/12">#12</a>`,
  ];
  for (const bodyHTML of htmls) assert.equal(gate.visualProof(bodyHTML, "ardia-browser/ardia"), "none", bodyHTML);
});

test("test-only, doc-only, CI-only and engine changes need no visual proof", () => {
  const changes = [
    ["crates/ui/src/tests/a11y_labels.rs", "crates/ui/src/onboarding/tests.rs", "crates/ui/src/sidebar/row_test.rs"],
    ["crates/state/src/tabs.rs", "scripts/dev/agent/land", "engine/chromium/ardia/core.cc", ".github/land/gate.cjs", "README.md"],
    ["apps/site/src/content/release-notes/1.2.0.md", "apps/site/src/data/release.json", "apps/site/src/data/bench.json", "apps/site/src/pages/llms.txt.ts", "apps/site/src/data/paint.test.ts"],
    ["crates/ui/src/settings/whats_sent.json", "crates/theme/src/tests/tokens.rs"],
  ];
  for (const files of changes) {
    for (const file of files) assert.equal(gate.isUiFile(file), false, file);
    assert.equal(verdictOf(uiPull({ files })).state, "success", files.join(", "));
  }
});

test("UI source in every visible surface needs visual proof", () => {
  const files = [
    "crates/ui/src/sidebar/row.rs",
    "crates/theme/src/tokens.rs",
    "apps/site/src/components/Hero.astro",
    "apps/site/src/styles/global.css",
  ];
  for (const file of files) {
    assert.equal(gate.isUiFile(file), true, file);
    assert.equal(verdictOf(uiPull({ files: [file] })).state, "failure", file);
  }
});

test("Dependabot needs no visual proof, and an unread rendered description or file list waits instead of passing", () => {
  assert.equal(verdictOf(uiPull({ author: { __typename: "Bot", login: "dependabot" } })).state, "success");
  assert.deepEqual(gate.visualFacts({ bodyHTML: "<p>Closes #12</p>" }), { state: "unknown", detail: "its changed files weren't read" });
  assert.equal(gate.visualFacts({ body: "Closes #12", files: { nodes: [] } }).state, "unknown");
  const verdict = evalGate({ contexts: green(), visual: null });
  assert.equal(verdict.state, "pending");
  assert.match(verdict.reasons.join("\n"), /Couldn't check whether it changes UI files/);
});

test("a PR with proof in its description is never paged for files, and one with more than 100 files is read to the end before it's judged", async () => {
  const proven = fakeGithub({ pulls: { 1: graphNode({ bodyHTML: `<p>Closes #12</p><video src="${PRIVATE_VIDEO}"></video>`, files: [], moreFiles: true }) } });
  assert.equal(gate.evaluate(await gate.readPull(proven, REPO, 1)).state, "success");
  assert.equal(proven.calls.filter((call) => call.query && call.query.includes("headRefOid baseRefOid files(")).length, 0);

  const hidden = fakeGithub({ pulls: { 1: graphNode({ files: ["scripts/a.sh"], moreFiles: true }) }, filePages: { 1: { f1: [sha(1), ["docs/a.md"], true], "f1+": [sha(1), [UI_FILE], false] } } });
  const pull = await gate.readPull(hidden, REPO, 1);
  assert.deepEqual(pull.visual, { state: "none", files: [UI_FILE], more: true });
  assert.equal(gate.evaluate(pull).state, "failure");
  assert.deepEqual(hidden.calls.filter((call) => call.query && call.query.includes("headRefOid baseRefOid files(")).map((call) => call.variables.after), ["f1", "f1+"]);

  const clean = fakeGithub({ pulls: { 1: graphNode({ files: ["scripts/a.sh"], moreFiles: true }) }, filePages: { 1: { f1: [sha(1), ["docs/a.md"], false] } } });
  assert.equal((await gate.readPull(clean, REPO, 1)).visual.state, "unneeded");

  const moved = fakeGithub({ pulls: { 1: graphNode({ files: ["scripts/a.sh"], moreFiles: true }) }, filePages: { 1: { f1: [sha(2), ["docs/a.md"], false] } } });
  const stale = await gate.readPull(moved, REPO, 1);
  assert.equal(stale.visual.state, "unknown");
  assert.equal(gate.evaluate(stale).state, "pending");

  const broken = fakeGithub({ pulls: { 1: graphNode({ files: ["scripts/a.sh"], moreFiles: true }) } });
  assert.match((await gate.readPull(broken, REPO, 1)).visual.detail, /no file page/);
});

test("the gate's PR query and the shepherd's read bodyHTML and changed files with the closing issues", () => {
  assert.match(gate.VISUAL_FIELDS, /bodyHTML files\(first: 100\) \{ totalCount pageInfo \{ hasNextPage endCursor \} nodes \{ path \} \}/);
  assert.ok(gate.FACT_FIELDS.includes(gate.ISSUE_FIELDS) && gate.FACT_FIELDS.includes(gate.VISUAL_FIELDS));
  const shepherd = fs.readFileSync(path.join(__dirname, "shepherd.cjs"), "utf8");
  assert.ok(gate.pullsQuery([1]).includes(gate.FACT_FIELDS));
  assert.match(shepherd, /gate\.readBatch\(/);
  assert.ok(!/gate\.resolveIssue\(/.test(shepherd));
});

test("the sweep judges a UI PR's visual proof the way its own run does", async () => {
  const blocked = graphNode({ number: 4, files: [UI_FILE], contexts: [conventionsNode, coderabbitNode, greptileNode, gateNode("COMPLETED", "FAILURE", gate.gateTitle(verdictOf(uiPull())))] });
  const github = fakeGithub({ sweepPages: [{ nodes: [blocked] }] });
  const changed = [];
  await gate.sweep(github, REPO, null, { write: async (head) => { changed.push(head); } });
  assert.deepEqual(changed, []);
});

test("an empty video tag, a single uploaded screenshot and status badges are never proof", () => {
  const none = [
    "<p>Closes #12</p><video></video>",
    "<p>Closes #12</p><video controls width=\"600\"></video>",
    "<p>Closes #12</p><video src=\"\"><source src=\"before.mp4\"></video>",
    "<p>Closes #12</p><img alt=\"tests\" src=\"https://img.shields.io/badge/tests-passing-green.png\"><img alt=\"cov\" src=\"https://codecov.io/gh/o/r/branch/main/graph/badge.png\">",
    "<p>Closes #12</p><img src=\"https://github.com/ardia-browser/ardia/actions/workflows/ci.yml/badge.svg\"><img src=\"https://badgen.net/badge/a/b.jpg\">",
    "<p>Closes #12</p><a href=\"https://vercel.com/new/clone\"><img alt=\"Deploy\" src=\"https://vercel.com/button\"></a><img alt=\"g\" src=\"https://greptile-static-assets.s3.amazonaws.com/badge.png\"><img alt=\"r\" src=\"https://storage.googleapis.com/coderabbit_public_assets/review.png\"><img alt=\"c\" src=\"https://coveralls.io/repos/github/o/r/badge.png\">",
  ];
  for (const bodyHTML of none) assert.equal(gate.visualProof(bodyHTML, "ardia-browser/ardia"), "none", bodyHTML);
  const single = [
    `<p>Closes #12</p><a href="${SHOT}"><img alt="After" src="${SHOT}"></a>`,
    `<p>Closes #12</p><img width="600" alt="After" src="${SHOT}">`,
    `<p>Closes #12</p><img alt="shot" src="${SHOT}"><img alt="ci" src="https://img.shields.io/badge/ci-green.png"><video></video>`,
    `<p>Closes #12</p><img alt="shot" src="${SHOT}"><a href="${SHOT}">${SHOT}</a>`,
    `<p>Closes #12</p><a href="https://private-user-images.githubusercontent.com/1597239/720822292-2a3b4c5d-6e7f-4a8b-9c0d-1e2f3a4b5c6d.png?jwt=tok"><img src="https://private-user-images.githubusercontent.com/1597239/720822292-2a3b4c5d-6e7f-4a8b-9c0d-1e2f3a4b5c6d.png?jwt=tok" alt="evidence"></a><a href="${SHOT}">Full size</a>`,
    `<p>Closes #12</p><img src="https://github-production-user-asset-6210df.s3.amazonaws.com/1597239/720822292-2a3b4c5d-6e7f-4a8b-9c0d-1e2f3a4b5c6d.png?X-Amz-Signature=sig" alt="evidence"><a href="${SHOT}">Full size</a>`,
    `<p>Closes #12</p><img src="https://objects.githubusercontent.com/github-production-user-asset-6210df/1597239/2a3b4c5d-6e7f-4a8b-9c0d-1e2f3a4b5c6d.png" alt="evidence"><a href="${SHOT}">Full size</a>`,
    `<p>Closes #12</p><img src="https://github-production-user-asset-6210df.s3.amazonaws.com/1597239/720822292-2a3b4c5d-6e7f-4a8b-9c0d-1e2f3a4b5c6d.png?X-Amz-Signature=sig" alt="evidence">`,
    `<p>Closes #12</p><img src="${SHOT}" alt="evidence"><img src="https://img.shields.io/badge/CI-pass-green" alt="before after">`,
    `<p>Closes #12</p><img src="${MEDIA}/frame.png"><img src="${MEDIA.replace(".com/", ".com:444/")}/frame.png">`,
    `<p>Closes #12</p><img src="https://github.com/ardia-browser/ardia/raw/media/demo/shot.png"><img src="https://github.com/ardia-browser/ardia/raw/refs/heads/media/demo/shot.png"><a href="https://raw.githubusercontent.com/ardia-browser/ardia/media/demo/shot.png">raw</a><a href="https://media.githubusercontent.com/media/ardia-browser/ardia/refs/heads/media/demo/shot.png">lfs</a>`,
  ];
  for (const bodyHTML of single) {
    assert.equal(gate.visualProof(bodyHTML, "ardia-browser/ardia"), "single", bodyHTML);
    assert.equal(verdictOf(uiPull({ bodyHTML })).state, "failure", bodyHTML);
  }
  assert.equal(gate.visualProof(`<video><picture><source src="${MEDIA}/clip.mp4"></picture></video>`, "ardia-browser/ardia"), "none");
  assert.equal(gate.visualProof(`<video src="${MEDIA}/frame.png"><source src="${MEDIA}/clip.mp4"></video>`, "ardia-browser/ardia"), "none");
  assert.equal(gate.visualProof(`<p>Be<em>fore</em> and After</p><img src="${SHOT}">`, "ardia-browser/ardia"), "shown");
  const shown = [
    `<p>Closes #12</p><img alt="one" src="${SHOT}"><img alt="two" src="${ATTACHMENT}">`,
    `<p>Closes #12</p><table><tr><td><img src="${SHOT}"></td><td><img src="${ATTACHMENT}"></td></tr></table>`,
    `<p>Closes #12</p><p>Before it clipped, after it fits:</p><img alt="fixed" src="${SHOT}">`,
    `<p>Closes #12</p><p>Recording: <a href="${ATTACHMENT}">${ATTACHMENT}</a></p>`,
  ];
  for (const bodyHTML of shown) assert.equal(gate.visualProof(bodyHTML, "ardia-browser/ardia"), "shown", bodyHTML);
});

test("nested code/pre blocks, quoted attributes with > and pathological HTML inputs are scanned linearly", () => {
  const hidden = [
    `<pre><code><video src="${PRIVATE_VIDEO}"></video></code></pre>`,
    `<code><a href="${ATTACHMENT}">${ATTACHMENT}</a></code>`,
    `<pre><code><code><img src="${MEDIA}/a.png"></code><img src="${MEDIA}/b.png"></code></pre>`,
    `<!-- <img src="${MEDIA}/a.png"> -->`,
  ];
  for (const bodyHTML of hidden) assert.equal(gate.visualProof(bodyHTML, "ardia-browser/ardia"), "none", bodyHTML);
  assert.equal(gate.visualProof(`<img alt="before > after" src="${MEDIA}/compare.png">`, "ardia-browser/ardia"), "shown");
  assert.equal(gate.visualProof(`<p>a < b</p><video src="${PRIVATE_VIDEO}"></video>`, "ardia-browser/ardia"), "shown");
  const long = `${"<img alt=\"x\" ".repeat(20000)}${"<!-- ".repeat(20000)}${"<code>".repeat(20000)}`;
  const started = process.hrtime.bigint();
  assert.equal(gate.visualProof(long, "ardia-browser/ardia"), "none");
  assert.ok(Number(process.hrtime.bigint() - started) / 1e6 < 500);
});

test("a changed-file list GitHub can't page to the end waits instead of passing as no UI change", async () => {
  const pageOne = graphNode({ files: ["scripts/a.sh"], moreFiles: true, fileCursor: null });
  assert.equal(gate.visualFacts(pageOne).state, "unknown");
  assert.equal(gate.evaluate(gate.toPull(pageOne, [conventionsNode, greptileNode].map(gate.normalizeContext), true)).state, "pending");
  assert.equal(gate.visualFacts(graphNode({ files: ["scripts/a.sh"], moreFiles: true, fileCursor: "" })).state, "unknown");
  const unpaged = { body: "Closes #12", bodyHTML: "<p>Closes #12</p>", files: { nodes: [{ path: "scripts/a.sh" }] } };
  assert.equal(gate.visualFacts(unpaged).state, "unknown");
  assert.equal(gate.visualFacts({ ...unpaged, files: { ...unpaged.files, totalCount: 1 } }).state, "unneeded");
  const cases = {
    "no paging info": { f1: [sha(1), ["docs/a.md"], false, null] },
    "no cursor": { f1: [sha(1), ["docs/a.md"], true, { hasNextPage: true, endCursor: null }] },
    "a cursor that doesn't move": { f1: [sha(1), ["docs/a.md"], true, { hasNextPage: true, endCursor: "f1" }] },
    "a cursor that loops back": { f1: [sha(1), ["docs/a.md"], true, { hasNextPage: true, endCursor: "f2" }], f2: [sha(1), ["docs/b.md"], true, { hasNextPage: true, endCursor: "f1" }] },
  };
  for (const [name, filePages] of Object.entries(cases)) {
    const github = fakeGithub({ pulls: { 1: graphNode({ files: ["scripts/a.sh"], moreFiles: true }) }, filePages: { 1: filePages } });
    const pull = await gate.readPull(github, REPO, 1);
    assert.equal(pull.visual.state, "unknown", name);
    assert.equal(gate.evaluate(pull).state, "pending", name);
    assert.ok(github.calls.filter((call) => call.query && call.query.includes("headRefOid baseRefOid files(")).length <= 2, name);
  }
});

test("a Dependabot PR never pages its changed files, while a PR labelled visual-proof-waived still does", async () => {
  const dependabot = fakeGithub({ pulls: { 1: graphNode({ files: ["scripts/a.sh"], moreFiles: true, author: { __typename: "Bot", login: "dependabot" } }) } });
  const exempt = await gate.readPull(dependabot, REPO, 1);
  assert.equal(exempt.visual.state, "exempt");
  assert.equal(gate.evaluate(exempt).state, "success");
  assert.equal(dependabot.calls.filter((call) => call.query && call.query.includes("headRefOid baseRefOid files(")).length, 0);
  const labelled = fakeGithub({ pulls: { 1: graphNode({ files: ["scripts/a.sh"], moreFiles: true, labels: ["visual-proof-waived"] }) }, filePages: { 1: { f1: [sha(1), [UI_FILE], false] } } });
  const pull = await gate.readPull(labelled, REPO, 1);
  assert.deepEqual(pull.visual, { state: "none", files: [UI_FILE], more: true });
  assert.equal(gate.evaluate(pull).state, "failure");
  const lookup = { number: 1, head: sha(1), labels: ["visual-proof-waived"], visual: { state: "lookup", proof: "none", after: "f1" } };
  assert.notEqual((await gate.resolveVisual(fakeGithub(), REPO, lookup)).visual.state, "waived");
});

test("snapshot images and Android config XML aren't UI changes, while Android resources are", () => {
  for (const file of ["mobile/shared/android/res-system/xml/backup_rules.xml", "mobile/shared/android/src/main/java/com/ardia/sync/SyncJoin.kt"]) {
    assert.equal(gate.isUiFile(file), false, file);
  }
  for (const file of ["mobile/shared/android/res-system/layout/widget_mac_tabs_initial.xml", "mobile/shared/android/res-launcher/mipmap-anydpi-v26/ic_launcher.xml", "mobile/shared/android/design/src/main/java/com/ardia/design/Colors.kt", "mobile/shared/android/design/src/main/res/values/strings.xml", "mobile/shared/src/materialSchemes.ts"]) {
    assert.equal(gate.isUiFile(file), true, file);
  }
});

test("arbitrary external hosts, non-media branches and other repositories never count as visual proof", () => {
  const rejected = [
    `<p><a href="https://example.invalid/1.png">1</a> <a href="https://example.invalid/2.png">2</a></p>`,
    `<p><img alt="before" src="https://example.invalid/before.png"><img alt="after" src="https://example.invalid/after.png"></p>`,
    `<video src="https://example.invalid/fake.mp4"></video>`,
    `<p><img src="https://raw.githubusercontent.com/ardia-browser/ardia/main/assets/before.png"><img src="https://raw.githubusercontent.com/ardia-browser/ardia/main/assets/after.png"></p>`,
    `<p><a href="https://raw.githubusercontent.com/ardia-browser/ardia/media/../main/before.mp4">clip</a></p>`,
    `<p><a href="https://raw.githubusercontent.com/other/repo/media/demo/before.mp4">clip</a></p>`,
    `<p><a href="https://github.com/other/repo/assets/123456/1f0c2d3e-4a5b-6c7d-8e9f-0a1b2c3d4e5f">clip</a></p>`,
    `<p><a href="http://raw.githubusercontent.com/ardia-browser/ardia/media/demo/before.mp4">clip</a></p>`,
  ];
  for (const bodyHTML of rejected) {
    assert.equal(gate.visualProof(bodyHTML, "ardia-browser/ardia"), "none", bodyHTML);
    assert.equal(verdictOf(uiPull({ bodyHTML })).state, "failure", bodyHTML);
  }
  const accepted = [
    `<p><a href="https://raw.githubusercontent.com/ardia-browser/ardia/refs/heads/media/demo/before.mp4">clip</a></p>`,
    `<p><a href="https://github.com/ardia-browser/ardia/raw/media/demo/before.mp4">clip</a></p>`,
    `<p><a href="https://github.com/ardia-browser/ardia/raw/refs/heads/media/demo/before.mp4">clip</a></p>`,
    `<p><a href="https://github.com/ardia-browser/ardia/blob/refs/heads/media/demo/before.mp4">clip</a></p>`,
    `<p><a href="https://github.com/ardia-browser/ardia/assets/123456/1f0c2d3e-4a5b-6c7d-8e9f-0a1b2c3d4e5f">clip</a></p>`,
  ];
  for (const bodyHTML of accepted) {
    assert.equal(gate.visualProof(bodyHTML, "ardia-browser/ardia"), "shown", bodyHTML);
    assert.equal(verdictOf(uiPull({ bodyHTML })).state, "success", bodyHTML);
  }
});

test("UI file names with backticks or newlines cannot inject Markdown into gate output", () => {
  const crafted = "apps/site/src/x` [click](https://phish.example)\n.png";
  const verdict = verdictOf(uiPull({ files: [crafted] }));
  assert.equal(verdict.state, "failure");
  const [reason] = verdict.reasons;
  assert.ok(!reason.includes("\n"), reason);
  assert.ok(reason.includes("`apps/site/src/x  [click](https://phish.example) .png`"), reason);
});

test("unvouched, draft, held or unqueued large PRs never page extra files, and cached heads avoid re-paging", async () => {
  const skipped = [
    { defaultLabels: ["vouch:unvouched", "land"] },
    { defaultLabels: ["vouch:trusted"] },
    { defaultLabels: ["vouch:trusted", "land", "hold"] },
    { isDraft: true },
  ];
  for (const options of skipped) {
    const github = fakeGithub({ pulls: { 1: graphNode({ files: ["scripts/a.sh"], moreFiles: true, ...options }) } });
    const pull = await gate.readPull(github, REPO, 1);
    assert.equal(pull.visual.state, "unknown");
    assert.equal(github.calls.filter((call) => call.query && call.query.includes("headRefOid baseRefOid files(")).length, 0);
  }
  const cache = {};
  const first = fakeGithub({ pulls: { 1: graphNode({ files: ["scripts/a.sh"], moreFiles: true }) }, filePages: { 1: { f1: [sha(1), [UI_FILE], false] } } });
  const pull1 = await gate.readPull(first, REPO, 1, undefined, cache);
  assert.equal(pull1.visual.state, "none");
  assert.equal(first.calls.filter((call) => call.query && call.query.includes("headRefOid baseRefOid files(")).length, 1);

  const second = fakeGithub({ pulls: { 1: graphNode({ bodyHTML: `<p>Closes #12</p><img alt="one" src="${SHOT}">`, files: ["scripts/a.sh"], moreFiles: true }) } });
  const pull2 = await gate.readPull(second, REPO, 1, undefined, cache);
  assert.equal(pull2.visual.state, "single");
  assert.equal(second.calls.filter((call) => call.query && call.query.includes("headRefOid baseRefOid files(")).length, 0);

  const baseMoved = fakeGithub({ pulls: { 1: graphNode({ baseOid: sha(8), files: ["scripts/a.sh"], moreFiles: true }) }, filePages: { 1: { f1: [sha(1), ["docs/a.md"], false, undefined, sha(8)] } } });
  const pull3 = await gate.readPull(baseMoved, REPO, 1, undefined, cache);
  assert.equal(pull3.visual.state, "unneeded");
  assert.equal(baseMoved.calls.filter((call) => call.query && call.query.includes("headRefOid baseRefOid files(")).length, 1);

  const baseShiftedMidPage = fakeGithub({ pulls: { 1: graphNode({ baseOid: sha(7), files: ["scripts/a.sh"], moreFiles: true }) }, filePages: { 1: { f1: [sha(1), ["docs/a.md"], false, undefined, sha(6)] } } });
  assert.equal((await gate.readPull(baseShiftedMidPage, REPO, 1)).visual.state, "unknown");
});

test("short file totals, drifting totals and check-page base drift fail closed", async () => {
  assert.equal(gate.visualFacts(graphNode({ files: ["scripts/a.sh"], fileTotal: 5, moreFiles: false })).state, "unknown");
  const shortLast = fakeGithub({ pulls: { 1: graphNode({ files: ["scripts/a.sh"], fileTotal: 5, moreFiles: true }) }, filePages: { 1: { f1: [sha(1), ["docs/a.md"], false, undefined, sha(9), 5] } } });
  assert.equal((await gate.readPull(shortLast, REPO, 1)).visual.state, "unknown");
  const shrinkingTotal = fakeGithub({ pulls: { 1: graphNode({ files: ["scripts/a.sh"], fileTotal: 5, moreFiles: true }) }, filePages: { 1: { f1: [sha(1), [UI_FILE], false, undefined, sha(9), 2] } } });
  const driftCache = {};
  assert.equal((await gate.readPull(shrinkingTotal, REPO, 1, undefined, driftCache)).visual.state, "unknown");
  assert.deepEqual(driftCache, {});
  const baseMovedInChecks = fakeGithub({
    pulls: { 1: graphNode({ baseOid: sha(2), files: ["docs/a.md"], hasNextPage: true }) },
    pages: { 1: graphNode({ baseOid: sha(3), files: [UI_FILE], hasNextPage: false }) },
  });
  const shifted = await gate.readPull(baseMovedInChecks, REPO, 1);
  assert.equal(shifted.complete, false);
  assert.equal(shifted.visual.state, "unknown");
});

const IP_ALLOW_LIST_MESSAGE = "Although you appear to have the correct authorization credentials, the `cursor` organization has an IP allow list enabled, and your IP address is not permitted to access this resource.";

function graphqlResponseError(data, errors) {
  return Object.assign(new Error(`Request failed due to following response errors:\n${errors.map((item) => ` - ${item.message}`).join("\n")}`), { name: "GraphqlResponseError", data, errors, response: { data, errors } });
}

function hideAppsBehindIpAllowList(github, extraErrors = () => []) {
  const answer = github.graphql;
  github.graphql = async (query, variables) => {
    const data = structuredClone(await answer(query, variables));
    const errors = [];
    const hide = (value, at) => {
      if (!value || typeof value !== "object") return;
      if (value.app && value.app.slug === "cursor") {
        value.app = null;
        errors.push({ type: "FORBIDDEN", path: [...at, "app"], message: IP_ALLOW_LIST_MESSAGE });
      }
      for (const [key, child] of Object.entries(value)) hide(child, [...at, Array.isArray(value) ? Number(key) : key]);
    };
    hide(data, []);
    errors.push(...extraErrors(query));
    if (errors.length) throw graphqlResponseError(data, errors);
    return data;
  };
  return github;
}

const cursorRunNode = { __typename: "CheckRun", databaseId: 6, name: "Cursor Bugbot", status: "COMPLETED", conclusion: "NEUTRAL", title: "", checkSuite: { databaseId: 61, app: { slug: "cursor" }, workflowRun: null } };
const cursorSuiteNode = { databaseId: 61, status: "COMPLETED", conclusion: "NEUTRAL", app: { slug: "cursor" }, workflowRun: null };
const reviewedByCursor = (options = {}) => graphNode({ contexts: [conventionsNode, coderabbitNode, greptileNode, cursorRunNode], suites: [cursorSuiteNode], ...options });

function recordingCore() {
  const warnings = [];
  return { warnings, info() {}, warning: (message) => warnings.push(String(message)) };
}

test("tolerateIpAllowList returns the data GitHub could read when only another organization's IP allow list hid fields", async () => {
  const data = { repository: { pullRequest: { number: 5, commits: { nodes: [{ commit: { checkSuites: { nodes: [{ app: null }] } } }] } } } };
  const hidden = { type: "FORBIDDEN", path: ["repository", "pullRequest", "commits", "nodes", 0, "commit", "checkSuites", "nodes", 0, "app"], message: IP_ALLOW_LIST_MESSAGE };
  const warnings = [];
  const github = gate.tolerateIpAllowList({ graphql: async () => { throw graphqlResponseError(data, [hidden, hidden]); } }, (message) => warnings.push(message));
  assert.equal(await github.graphql("q", {}), data);
  assert.equal(warnings.length, 1);
  assert.match(warnings[0], /2 field\(s\) .*IP allow list.*repository\.pullRequest\.commits\.nodes\.0\.commit\.checkSuites\.nodes\.0\.app/);
  assert.equal(gate.tolerateIpAllowList(github, () => {}), github, "wrapping twice keeps one wrapper");
});

test("tolerateIpAllowList rethrows every other GraphQL error unchanged", async () => {
  const data = { repository: {} };
  const ip = { type: "FORBIDDEN", path: ["repository", "x"], message: IP_ALLOW_LIST_MESSAGE };
  const rejected = {
    "another FORBIDDEN": graphqlResponseError(data, [{ type: "FORBIDDEN", path: ["repository"], message: "Resource not accessible by integration" }]),
    "an IP allow list beside a NOT_FOUND": graphqlResponseError(data, [ip, { type: "NOT_FOUND", path: ["repository", "y"], message: "Could not resolve" }]),
    "no data": graphqlResponseError(undefined, [ip]),
    "null data": graphqlResponseError(null, [ip]),
    "no errors": graphqlResponseError(data, []),
    "an IP allow list message without its type": graphqlResponseError(data, [{ path: ["repository"], message: IP_ALLOW_LIST_MESSAGE }]),
    "a network error": Object.assign(new Error("socket hang up"), { status: 502 }),
  };
  for (const [name, error] of Object.entries(rejected)) {
    const warnings = [];
    const github = gate.tolerateIpAllowList({ graphql: async () => { throw error; } }, (message) => warnings.push(message));
    await assert.rejects(github.graphql("q", {}), (thrown) => thrown === error, name);
    assert.deepEqual(warnings, [], name);
  }
});

test("a pull request event still gates a head when another organization's IP allow list hides a review app's check suite", async () => {
  const github = hideAppsBehindIpAllowList(fakeGithub({ pulls: { 5: reviewedByCursor({ number: 5 }) }, issues: { 12: "Issue" } }));
  const recorder = recordingCore();
  await gate.run({ github, context: { repo: REPO, eventName: "pull_request_target", payload: { pull_request: { number: 5, head: { sha: sha(5) } } } }, core: recorder });
  const [create] = writes(github);
  assert.equal(create.params.head_sha, sha(5));
  assert.equal(create.params.conclusion, "success");
  assert.match(recorder.warnings.join("\n"), /IP allow list/);
});

test("the sweep reads past another organization's IP allow list and skips pull requests GitHub nulled", async () => {
  const github = hideAppsBehindIpAllowList(fakeGithub({ sweepPages: [{ nodes: [null, reviewedByCursor({ number: 2, labels: ["hold"] })] }], listPages: [[null]], issues: { 12: "Issue" } }));
  const changed = [];
  const recorder = recordingCore();
  await gate.sweep(gate.tolerateIpAllowList(github, recorder.warning), REPO, recorder, { write: async (head, numbers) => { changed.push([head, numbers]); } });
  assert.deepEqual(changed, [[sha(2), [2]]]);
  assert.match(recorder.warnings.join("\n"), /IP allow list/);
});

test("the gate holds a head pending, never green, when GitHub answers with any other GraphQL error", async () => {
  const github = hideAppsBehindIpAllowList(fakeGithub({ pulls: { 5: reviewedByCursor({ number: 5 }) }, search: { [sha(5)]: [5] }, issues: { 12: "Issue" } }), (query) => (query.includes("pullRequest(number") ? [{ type: "FORBIDDEN", path: ["repository"], message: "Resource not accessible by integration" }] : []));
  await assert.rejects(gate.run({ github, context: { repo: REPO, eventName: "pull_request_target", payload: { pull_request: { number: 5, head: { sha: sha(5) } } } }, core: recordingCore() }), (error) => error.name === "GraphqlResponseError");
  assert.deepEqual(writes(github).map((call) => call.params.status), ["in_progress"]);
});

test("a check run, check suite or label GitHub nulled holds the verdict pending instead of reading as passed", () => {
  const cases = {
    "check run": graphNode({ contexts: [conventionsNode, greptileNode, null] }),
    "check suite": graphNode({ suites: [null] }),
    label: graphNode(),
  };
  cases.label.labels.nodes.push(null);
  for (const [name, pull] of Object.entries(cases)) {
    const verdict = gate.evaluate(gate.pullFromSweepNode(pull));
    assert.equal(verdict.state, "pending", name);
  }
  assert.equal(gate.evaluate(gate.pullFromSweepNode(graphNode())).state, "success");
});

test("a changed file GitHub nulled leaves visual proof unknown instead of unneeded, on the first page and on later pages", async () => {
  const first = graphNode({ files: ["docs/a.md"], fileTotal: 2 });
  first.files.nodes.push(null);
  assert.equal(gate.visualFacts(first).state, "unknown");
  assert.equal(gate.visualFacts(graphNode({ files: ["docs/a.md"] })).state, "unneeded");
  const paged = fakeGithub({ pulls: { 1: graphNode({ files: ["scripts/a.sh"], moreFiles: true }) } });
  const answer = paged.graphql;
  paged.graphql = async (query, variables) => {
    if (!query.includes("headRefOid baseRefOid files(")) return answer(query, variables);
    return { repository: { pullRequest: { headRefOid: sha(1), baseRefOid: sha(9), files: { totalCount: 3, pageInfo: { hasNextPage: false, endCursor: null }, nodes: [{ path: "docs/a.md" }, null] } } } };
  };
  const pull = await gate.readPull(paged, REPO, 1, new Map(), new Map());
  assert.equal(pull.visual.state, "unknown");
});

test("a pull request GitHub nulled on the gated head holds the head pending instead of judging only the PRs it could see", async () => {
  const github = fakeGithub({ pulls: { 5: graphNode({ number: 5 }) }, issues: { 12: "Issue" } });
  const answer = github.graphql;
  github.graphql = async (query, variables) => {
    if (!query.includes("associatedPullRequests")) return answer(query, variables);
    return { repository: { object: { associatedPullRequests: { nodes: [{ number: 5, state: "OPEN", headRefOid: variables.sha }, null] } } } };
  };
  await assert.rejects(gate.run({ github, context: { repo: REPO, eventName: "pull_request_target", payload: { pull_request: { number: 5, head: { sha: sha(5) } } } }, core: recordingCore() }), /hid a pull request/);
  assert.deepEqual(writes(github).map((call) => call.params.status), ["in_progress"]);
});

test("a nulled repository or same-head PR connection holds the head pending instead of reading as no other PRs", async () => {
  const answers = {
    repository: { repository: null },
    connection: { repository: { object: { associatedPullRequests: null } } },
  };
  for (const [name, hidden] of Object.entries(answers)) {
    const github = fakeGithub({ pulls: { 5: graphNode({ number: 5 }) }, issues: { 12: "Issue" } });
    const answer = github.graphql;
    github.graphql = async (query, variables) => (query.includes("associatedPullRequests") ? hidden : answer(query, variables));
    await assert.rejects(gate.run({ github, context: { repo: REPO, eventName: "pull_request_target", payload: { pull_request: { number: 5, head: { sha: sha(5) } } } }, core: recordingCore() }), /hid the pull requests on this head/, name);
    assert.deepEqual(writes(github).map((call) => call.params.status), ["in_progress"], name);
  }
});

const PILL_PATCH = [
  "@@ -580,1 +580,5 @@",
  "-        .when(selected, |this| this.bg(selected_fill(c)))",
  "+        .when(selected, |this| this.child(div().rounded_full()))",
].join("\n");

test("a desktop UI PR adding visible chrome fails the gate until it has ui-approved, even with a bug label and video", async () => {
  const videoBody = `<p>Closes #9161</p><video src="${PRIVATE_VIDEO}"></video>`;
  const files = ["crates/ui/src/omnibox/view.rs"];
  const prFiles = { 5: [{ filename: files[0], patch: PILL_PATCH, changes: 2, additions: 1, deletions: 1 }] };
  const blocked = fakeGithub({ pulls: { 5: graphNode({ number: 5, files, bodyHTML: videoBody, labels: ["bug"] }) }, prFiles });
  await gate.gateHead(blocked, REPO, sha(5), [5], null);
  const [create] = writes(blocked);
  assert.equal(create.params.conclusion, "failure");
  assert.match(create.params.output.summary, /Needs human UI sign-off \(`ui-approved` label or current-head review\): adds or moves visible UI chrome or Settings controls in `crates\/ui\/src\/omnibox\/view\.rs` \(new_element, new_chrome_shape\) — a bug-fix issue or label never waives UI design review/);
  assert.match(create.params.output.summary, /After reviewing before\/after visual proof, a reviewer in \.github\/UI_APPROVERS\.td \(@mantrakp04, @shivamhwp, @araeyn\) can approve the current head on GitHub/);
  assert.match(create.params.output.summary, /add ui-approved or explicitly ask their agent in chat to add it/);
  assert.match(create.params.output.summary, /If neither has label access, ask a maintainer who does/);
  assert.equal(blocked.calls.filter((call) => call.kind === "listFiles").length, 1);

  const approved = fakeGithub({ pulls: { 5: graphNode({ number: 5, files, bodyHTML: videoBody, labels: ["bug", gate.UI_APPROVED] }) }, prFiles });
  await gate.gateHead(approved, REPO, sha(5), [5], null);
  assert.equal(writes(approved)[0].params.conclusion, "success");
  assert.equal(approved.calls.filter((call) => call.kind === "listFiles").length, 0);
});

test("non-UI PRs, Dependabot, pure desktop UI bug fixes and reverts pass without ui-approved", async () => {
  const nonUi = fakeGithub({ pulls: { 1: graphNode({ number: 1, files: ["crates/state/src/tabs.rs"] }) } });
  const pullNonUi = await gate.readPull(nonUi, REPO, 1);
  assert.equal(pullNonUi.uiSurface.state, "unneeded");
  assert.equal(gate.evaluate(pullNonUi).state, "success");
  assert.equal(nonUi.calls.filter((call) => call.kind === "listFiles").length, 0);

  const dependabot = fakeGithub({ pulls: { 2: graphNode({ number: 2, files: [UI_FILE], author: { __typename: "Bot", login: "dependabot" } }) } });
  const pullBot = await gate.readPull(dependabot, REPO, 2);
  assert.equal(pullBot.uiSurface.state, "exempt");
  assert.equal(gate.evaluate(pullBot).state, "success");
  assert.equal(dependabot.calls.filter((call) => call.kind === "listFiles").length, 0);

  const videoBody = `<p>Closes #12</p><video src="${PRIVATE_VIDEO}"></video>`;
  const colorFix = fakeGithub({
    pulls: { 3: graphNode({ number: 3, files: [UI_FILE], bodyHTML: videoBody }) },
    prFiles: { 3: [{ filename: UI_FILE, patch: "@@ -1,1 +1,1 @@\n-    .px(px(8.0))\n+    .px(px(10.0))", changes: 2, additions: 1, deletions: 1 }] },
  });
  const pullFix = await gate.readPull(colorFix, REPO, 3);
  assert.equal(pullFix.uiSurface.state, "clean");
  assert.equal(gate.evaluate(pullFix).state, "success");
});

test("truncated patches, API failures and over-limit PRs fail closed as pending for UI surfaces", async () => {
  const videoBody = `<p>Closes #12</p><video src="${PRIVATE_VIDEO}"></video>`;
  const truncated = fakeGithub({
    pulls: { 1: graphNode({ number: 1, files: [UI_FILE], bodyHTML: videoBody }) },
    prFiles: { 1: [{ filename: UI_FILE, status: "modified", changes: 500, additions: 400, deletions: 100 }] },
  });
  const pullTrunc = await gate.readPull(truncated, REPO, 1);
  assert.equal(pullTrunc.uiSurface.state, "unknown");
  const verdictTrunc = gate.evaluate(pullTrunc);
  assert.equal(verdictTrunc.state, "pending");
  assert.match(verdictTrunc.reasons.join("\n"), /Couldn't check whether it changes UI surfaces: GitHub omitted the patch/);

  const errored = fakeGithub({
    pulls: { 2: graphNode({ number: 2, files: [UI_FILE], bodyHTML: videoBody }) },
    prFilesError: Object.assign(new Error("Server Error"), { status: 502 }),
  });
  const pullErr = await gate.readPull(errored, REPO, 2);
  assert.equal(pullErr.uiSurface.state, "unknown");
  assert.equal(gate.evaluate(pullErr).state, "pending");

  let pagesFetched = 0;
  const overLimit = fakeGithub({
    pulls: { 3: graphNode({ number: 3, files: ["scripts/a.sh"], moreFiles: true, bodyHTML: videoBody }) },
    prFiles: {
      3: () => {
        pagesFetched += 1;
        return { data: Array.from({ length: 100 }, (_, i) => ({ filename: `docs/f${pagesFetched}-${i}.md`, patch: "@@ -1 +1 @@\n+x" })), headers: { link: '<https://api.github.com/next>; rel="next"' } };
      },
    },
  });
  const pullOver = await gate.readPull(overLimit, REPO, 3);
  assert.equal(pagesFetched, 10);
  assert.equal(pullOver.uiSurface.state, "unknown");
  assert.match(pullOver.uiSurface.detail, /more than 1000 files/);
});

test("unvouched, draft, held or unqueued UI PRs never fetch patches, and cached heads avoid re-fetching", async () => {
  const skipped = [
    { defaultLabels: ["vouch:unvouched", "land"] },
    { defaultLabels: ["vouch:trusted"] },
    { defaultLabels: ["vouch:trusted", "land", "hold"] },
    { isDraft: true },
  ];
  for (const options of skipped) {
    const github = fakeGithub({ pulls: { 1: graphNode({ files: [UI_FILE], ...options }) } });
    const pull = await gate.readPull(github, REPO, 1);
    assert.equal(pull.uiSurface.state, "unknown");
    assert.equal(github.calls.filter((call) => call.kind === "listFiles").length, 0);
  }
  const cache = {};
  const videoBody = `<p>Closes #12</p><video src="${PRIVATE_VIDEO}"></video>`;
  const first = fakeGithub({
    uiBlobs: { blob0: { text: "" }, blob1: { text: "div().rounded_full()" } },
    pulls: { 1: graphNode({ files: [UI_FILE], bodyHTML: videoBody }) },
    prFiles: { 1: [{ filename: UI_FILE, patch: PILL_PATCH, changes: 2, additions: 1, deletions: 1 }] },
  });
  const pull1 = await gate.readPull(first, REPO, 1, undefined, undefined, cache);
  assert.equal(pull1.uiSurface.state, "needs_approval");
  assert.equal(first.calls.filter((call) => call.kind === "listFiles").length, 1);

  const second = fakeGithub({ pulls: { 1: graphNode({ files: [UI_FILE], bodyHTML: videoBody }) } });
  const pull2 = await gate.readPull(second, REPO, 1, undefined, undefined, cache);
  assert.equal(pull2.uiSurface.state, "needs_approval");
  assert.equal(second.calls.filter((call) => call.kind === "listFiles").length, 0);

  const baseMoved = fakeGithub({
    pulls: { 1: graphNode({ baseOid: sha(8), files: [UI_FILE], bodyHTML: videoBody }) },
    prFiles: { 1: [{ filename: UI_FILE, patch: "@@ -1 +1 @@\n-    .px(px(8.0))\n+    .px(px(10.0))", changes: 2, additions: 1, deletions: 1 }] },
  });
  const pull3 = await gate.readPull(baseMoved, REPO, 1, undefined, undefined, cache);
  assert.equal(pull3.uiSurface.state, "clean");
  assert.equal(baseMoved.calls.filter((call) => call.kind === "listFiles").length, 1);
});

test("UI surface filenames with backticks or newlines cannot inject Markdown into gate output", () => {
  const verdict = evalGate({
    contexts: green(),
    uiSurface: { state: "needs_approval", files: ["crates/ui/src/x` [click](https://phish.example)\n.rs"], signals: ["new_element"], more: false },
  });
  assert.equal(verdict.state, "failure");
  assert.ok(!verdict.reasons[0].includes("\n"));
  assert.ok(verdict.reasons[0].includes("`crates/ui/src/x  [click](https://phish.example) .rs`"));
});

test("a mid-fetch head or base move is returned as unknown and never cached under the old UI surface key", async () => {
  const videoBody = `<p>Closes #12</p><video src="${PRIVATE_VIDEO}"></video>`;
  const cache = {};
  const headMoved = fakeGithub({
    pulls: { 1: graphNode({ number: 1, head: sha(1), baseOid: sha(9), files: [UI_FILE], bodyHTML: videoBody }) },
    prFiles: { 1: [{ filename: UI_FILE, patch: PILL_PATCH, changes: 2, additions: 1, deletions: 1 }] },
    revisions: { 1: { headRefOid: sha(2), baseRefOid: sha(9) } },
  });
  const pullHeadMoved = await gate.readPull(headMoved, REPO, 1, undefined, undefined, cache);
  assert.equal(pullHeadMoved.uiSurface.state, "unknown");
  assert.match(pullHeadMoved.uiSurface.detail, /head or base moved while its UI diff was read/);
  assert.deepEqual(cache, {});

  const baseMoved = fakeGithub({
    pulls: { 1: graphNode({ number: 1, head: sha(1), baseOid: sha(9), files: [UI_FILE], bodyHTML: videoBody }) },
    prFiles: { 1: [{ filename: UI_FILE, patch: PILL_PATCH, changes: 2, additions: 1, deletions: 1 }] },
    revisions: { 1: { headRefOid: sha(1), baseRefOid: sha(8) } },
  });
  const pullBaseMoved = await gate.readPull(baseMoved, REPO, 1, undefined, undefined, cache);
  assert.equal(pullBaseMoved.uiSurface.state, "unknown");
  assert.match(pullBaseMoved.uiSurface.detail, /head or base moved while its UI diff was read/);
  assert.deepEqual(cache, {});
});

test("serve() reuses issue, visual, and UI surface caches across passes and into gateHead(), while retrying transient issue errors", async () => {
  const clock = serveClock();
  const cleanPatch = "@@ -1 +1 @@\n-    .px(px(8.0))\n+    .px(px(10.0))";
  const uiPull = graphNode({
    number: 1,
    base: "stack/a",
    closing: [],
    body: "Closes #12",
    bodyHTML: `<p>Closes #12</p><video src="${PRIVATE_VIDEO}"></video>`,
    files: [UI_FILE],
    contexts: [conventionsNode, coderabbitNode, runningNode, waitingGate()],
  });
  const waitingGate2 = () => gateNode("IN_PROGRESS", null, "Waiting: Running: Mac / late", 10);
  const pagedPull = graphNode({
    number: 2,
    head: sha(2),
    files: ["crates/state/src/lib.rs"],
    moreFiles: true,
    fileTotal: 2,
    body: "Closes #12",
    bodyHTML: "<p>Closes #12</p>",
    contexts: [conventionsNode, coderabbitNode, runningNode, waitingGate2()],
  });
  let fileQueries = 0;
  let issueQueries = 0;
  const github = fakeGithub({
    queue: () => {
      if (clock.minutes() >= 5) {
        const done = { ...failedNode, conclusion: "SUCCESS" };
        uiPull.commits.nodes[0].commit.statusCheckRollup.contexts.nodes = [conventionsNode, coderabbitNode, done, writes(github).some((w) => w.params.head_sha === sha(1) || w.params.check_run_id === 9) ? greenGate() : waitingGate()];
        pagedPull.commits.nodes[0].commit.statusCheckRollup.contexts.nodes = [conventionsNode, coderabbitNode, done, writes(github).some((w) => w.params.head_sha === sha(2) || w.params.check_run_id === 10) ? greenGate() : waitingGate2()];
      }
      return [uiPull, pagedPull];
    },
    sweepPages: Array.from({ length: 20 }, () => ({ nodes: [] })),
    pulls: { 1: uiPull, 2: pagedPull },
    issues: { 12: "Issue" },
    filePages: {
      2: { f1: [sha(2), ["crates/state/src/other.rs"], false, undefined, sha(9), 2] },
    },
    prFiles: {
      1: [{ filename: UI_FILE, patch: cleanPatch, changes: 2, additions: 1, deletions: 1 }],
      2: [{ filename: "crates/state/src/lib.rs", patch: "@@ -1 +1 @@\n-a\n+b", changes: 2, additions: 1, deletions: 1 }],
    },
  });
  const rawGraphql = github.graphql;
  github.graphql = async (query, variables) => {
    if (query.includes("files(first:") && query.includes("$after: String") && query.includes("$number: Int!") && !query.includes("statusCheckRollup")) fileQueries += 1;
    if (query.includes("issueOrPullRequest")) issueQueries += 1;
    return rawGraphql(query, variables);
  };
  await gate.serve({ github, context: finishedElsewhere, core: null, ...clock });
  assert.equal(clock.minutes(), 6);
  assert.equal(github.calls.filter((call) => call.kind === "listFiles").length, 2);
  assert.equal(fileQueries, 1);
  assert.equal(issueQueries, 1);

  const issueCache = new Map();
  let attempts = 0;
  const flakyIssue = {
    graphql: async () => {
      attempts += 1;
      if (attempts === 1) throw new Error("502 Bad Gateway");
      return { repository: { i0: { __typename: "Issue" } } };
    },
  };
  const stacked = { issue: { state: "lookup", base: "stack/a", numbers: [12] } };
  const firstTry = await gate.resolveIssue(flakyIssue, REPO, stacked, issueCache);
  assert.equal(firstTry.issue.state, "unknown");
  const secondTry = await gate.resolveIssue(flakyIssue, REPO, stacked, issueCache);
  assert.deepEqual(secondTry.issue, { state: "linked", numbers: [12] });
  const thirdTry = await gate.resolveIssue(flakyIssue, REPO, stacked, issueCache);
  assert.deepEqual(thirdTry.issue, { state: "linked", numbers: [12] });
  assert.equal(attempts, 2);
});

test("serve() does not cache a truncated UI surface patch across passes and settles once GitHub returns the patch", async () => {
  const clock = serveClock();
  const cleanPatch = "@@ -1 +1 @@\n-    .px(px(8.0))\n+    .px(px(10.0))";
  const videoBody = `<p>Closes #12</p><video src="${PRIVATE_VIDEO}"></video>`;
  let gateWritten = null;
  const pull = graphNode({
    number: 1,
    files: [UI_FILE],
    bodyHTML: videoBody,
    contexts: [conventionsNode, coderabbitNode],
  });
  let listCalls = 0;
  const github = fakeGithub({
    queue: () => {
      pull.commits.nodes[0].commit.statusCheckRollup.contexts.nodes = gateWritten ? [conventionsNode, coderabbitNode, gateWritten] : [conventionsNode, coderabbitNode];
      return [pull];
    },
    sweepPages: Array.from({ length: 10 }, () => ({ nodes: [] })),
    pulls: { 1: pull },
    prFiles: { 1: [] },
  });
  github.paginate = async (fn, params, map) => {
    github.calls.push({ kind: "listFiles", params });
    listCalls += 1;
    const data = listCalls <= 2
      ? [{ filename: UI_FILE, status: "modified", changes: 2, additions: 1, deletions: 1 }]
      : [{ filename: UI_FILE, status: "modified", patch: cleanPatch, changes: 2, additions: 1, deletions: 1 }];
    return map ? map({ data, headers: {} }, () => {}) : data;
  };
  const recordGate = (kind) => async (params) => {
    github.calls.push({ kind, params });
    gateWritten = gateNode(params.status === "completed" ? "COMPLETED" : "IN_PROGRESS", params.conclusion ? params.conclusion.toUpperCase() : null, params.output.title, 77);
  };
  github.rest.checks.create = recordGate("create");
  github.rest.checks.update = recordGate("update");
  await gate.serve({ github, context: finishedElsewhere, core: null, ...clock });
  assert.equal(clock.minutes(), 2);
  assert.equal(listCalls, 3);
  assert.deepEqual(
    writes(github).map(({ kind, params }) => [kind, params.conclusion || params.status]),
    [["create", "in_progress"], ["update", "success"]],
  );
});

function queryCost(query) {
  const multipliers = [1];
  let next = 1;
  let requests = 0;
  for (const [token, count] of query.slice(query.indexOf("{")).matchAll(/\((?:[^()]*?\b(?:first|last): (\d+))?[^()]*\)|[{}]/g)) {
    if (token === "{") {
      multipliers.push(multipliers.at(-1) * next);
      next = 1;
    } else if (token === "}") multipliers.pop();
    else if (count) {
      requests += multipliers.at(-1);
      next = Number(count);
    }
  }
  return Math.max(1, Math.round(requests / 100));
}

const batchReads = (github) => github.calls.filter(({ kind, query }) => kind === "graphql" && /p\d+: pullRequest\(/.test(query)).length;
const stubWrite = async () => ({ action: "none", status: "completed" });

test("every query the gate sends costs one GraphQL point, and the cost model matches what GitHub charged", () => {
  const page = (threads) => `query { repository(owner: "o") { pullRequests(first: 20) { nodes { a(first: 100) { x } b(first: 100) { x } c(first: 50) { x } d(first: 100) { nodes { ${threads} } } e(first: 100) { x } commits(last: 1) { nodes { commit { f(first: 100) { x } g(first: 100) { x } } } } } } } }`;
  assert.equal(queryCost(page("isResolved comments(first: 1) { x }")), 22);
  assert.equal(queryCost(page("isResolved")), 2);
  for (const [name, query] of Object.entries(gate.QUERIES)) assert.equal(queryCost(query), 1, name);
  assert.equal(queryCost(gate.pullsQuery(Array.from({ length: gate.PULL_BATCH }, (_, index) => index + 1))), 1);
  assert.equal(queryCost(gate.pullsQuery(Array.from({ length: 2 * gate.PULL_BATCH }, (_, index) => index + 1))), 2);
  assert.ok(!/comments\(/.test(gate.REVIEW_THREAD_FIELDS), "the shepherd reads these fields too");
  const { BOARD_QUERY, STALLED_QUERY, PAGE } = require("./shepherd.cjs");
  assert.equal(PAGE, 100);
  for (const [name, query] of Object.entries({ BOARD_QUERY, STALLED_QUERY })) {
    assert.equal(queryCost(query), 1, name);
    assert.ok(query.includes(gate.BUDGET_FIELDS), name);
  }
});

test("a queued PR nothing changed on is not read again until ten minutes pass, and any change reads it at once", async () => {
  const pull = graphNode({ number: 1, contexts: [conventionsNode, coderabbitNode, runningNode, waitingGate()] });
  const github = fakeGithub({ queue: () => [pull], pulls: { 1: pull } });
  const judged = new Map();
  const pass = async (minutes) => {
    const before = batchReads(github);
    const result = await gate.sweep(github, REPO, null, { now: minutes * 60_000, autoMerge: false, write: stubWrite, judged });
    return [batchReads(github) - before, result.waiting];
  };
  assert.deepEqual(await pass(0), [1, true]);
  assert.deepEqual(await pass(1), [0, true]);
  assert.deepEqual(await pass(9), [0, true]);
  assert.deepEqual(await pass(10), [1, true]);
  assert.deepEqual(await pass(11), [0, true]);
  const changes = [
    () => { pull.updatedAt = "2026-12-26T00:00:00Z"; },
    () => { pull.baseRefOid = sha(7); },
    () => { pull.reviewThreads = { totalCount: 1, nodes: [crThread({ isResolved: true })] }; },
    () => { pull.commits.nodes[0].commit.checkSuites = { totalCount: 1, nodes: [{ databaseId: 5, status: "COMPLETED", conclusion: "SUCCESS", app: { slug: "github-actions" }, workflowRun: null }] }; },
  ];
  for (const field of ["number headRefOid baseRefOid updatedAt", "nodes { updatedAt }", "nodes { isResolved }", "nodes { databaseId status conclusion updatedAt }", "checkRunCountsByState { state count }", "statusContextCountsByState { state count }"]) assert.ok(gate.QUERIES.QUEUE_QUERY.includes(field), field);
  for (const change of changes) {
    change();
    assert.equal((await pass(12))[0], 1, String(change));
    assert.equal((await pass(12))[0], 0, String(change));
  }
});

test("a verdict reached from a partial read is never remembered", async () => {
  const pull = graphNode({ number: 1, closingTotal: null, contexts: [conventionsNode, coderabbitNode] });
  const { evaluate, toPull, normalizeContext } = gate;
  const verdict = evaluate(toPull(pull, [conventionsNode, coderabbitNode].map(normalizeContext), true));
  assert.equal(verdict.state, "pending");
  pull.commits.nodes[0].commit.statusCheckRollup.contexts.nodes.push(gateNode("IN_PROGRESS", null, gate.gateTitle(verdict)));
  const github = fakeGithub({ queue: () => [pull] });
  const judged = new Map();
  for (let pass = 1; pass <= 2; pass += 1) {
    await gate.sweep(github, REPO, null, { autoMerge: false, write: stubWrite, judged });
    assert.deepEqual([batchReads(github), judged.size], [pass, 0]);
  }
});

test("a verdict reached without every comment is read again each pass, since the Codex summary could be among the rest", async () => {
  for (const [totalCount, reads] of [[50, 1], [51, 2]]) {
    const pull = graphNode({ number: 1, comments: { totalCount, nodes: Array.from({ length: 50 }, () => ({ author: null, body: "x" })) }, contexts: [conventionsNode, coderabbitNode, greenGate()] });
    const github = fakeGithub({ queue: () => [pull] });
    const judged = new Map();
    for (let pass = 0; pass < 2; pass += 1) await gate.sweep(github, REPO, null, { autoMerge: false, write: stubWrite, judged });
    assert.equal(batchReads(github), reads, `${totalCount} comments`);
  }
});

test("the sweep stops asking as soon as any answer shows the budget under the reserve: between list pages, between lists, and between heads", async () => {
  const resetAt = "2026-12-22T02:00:00.000Z";
  const held = (number) => graphNode({ number, labels: ["hold"] });
  const run = async (answersAboveReserve, options) => {
    let answers = 0;
    const github = fakeGithub({ ...options, budget: () => ({ remaining: (answers += 1) > answersAboveReserve ? gate.BUDGET_RESERVE - 1 : gate.BUDGET_RESERVE, resetAt }) });
    const judged = [];
    const result = await gate.sweep(github, REPO, null, { write: async (head) => { judged.push(head); } });
    return { asked: github.calls.length, judged, resumeAt: result.resumeAt, waiting: result.waiting };
  };
  const pages = () => ({ queue: [held(1)], sweepPages: [{ more: true, nodes: [held(2)] }, { nodes: [held(3)] }] });
  const paused = { resumeAt: Date.parse(resetAt), waiting: true };
  assert.deepEqual(await run(0, pages()), { asked: 1, judged: [], ...paused });
  assert.deepEqual(await run(1, pages()), { asked: 2, judged: [], ...paused });
  assert.deepEqual(await run(2, pages()), { asked: 3, judged: [], ...paused });
  assert.deepEqual(await run(3, pages()), { asked: 4, judged: [], ...paused });
  assert.deepEqual(await run(4, pages()), { asked: 4, judged: [sha(1), sha(2), sha(3)], resumeAt: undefined, waiting: false });
  for (const [name, query] of Object.entries({ ...gate.QUERIES, batch: gate.pullsQuery([1]) })) assert.ok(query.includes("rateLimit { remaining resetAt }"), name);
});

test("a head being judged is finished before the sweep pauses, so a green is still confirmed", async () => {
  const clock = serveClock();
  const resetAt = clock.now() + 90 * 60_000;
  const pulls = { 1: graphNode({ number: 1 }), 2: graphNode({ number: 2 }) };
  const github = fakeGithub({ queue: Object.values(pulls), pulls, budget: () => ({ remaining: writes(github).length ? gate.BUDGET_RESERVE - 1 : 5000, resetAt: new Date(resetAt).toISOString() }) });
  await gate.serve({ github, context: { ...finishedElsewhere, eventName: "schedule" }, core: null, ...clock });
  assert.deepEqual(written(github), ["1:success"]);
  const heads = github.calls.filter(({ query }) => query && query.includes("associatedPullRequests")).map(({ variables }) => variables.sha);
  assert.deepEqual(heads, [sha(1), sha(1)]);
  assert.equal(clock.minutes(), 0);
});

test("a rate limit is recognized as an HTTP refusal or a GraphQL error, and other failures aren't", () => {
  const now = 1_000_000;
  const headers = { "x-ratelimit-remaining": "0", "x-ratelimit-reset": "5000" };
  const limit = (fields, message = "API rate limit exceeded") => gate.limitResetAt(Object.assign(new Error(message), fields), now);
  assert.equal(limit({ status: 403, response: { headers } }), 5_000_000);
  assert.equal(limit({ status: 429, response: { headers } }, "Forbidden"), 5_000_000);
  assert.equal(limit({ errors: [{ type: "RATE_LIMIT" }], headers }), 5_000_000);
  assert.equal(limit({ status: 403, response: { headers: { "retry-after": "30", "x-ratelimit-remaining": "9" } } }), now + 30_000);
  assert.equal(limit({ status: 403, response: { headers: { "x-ratelimit-remaining": "9", "x-ratelimit-reset": "5000" } } }, "You have exceeded a secondary rate limit"), now + gate.PASS_EVERY_MS);
  assert.equal(limit({ status: 403, response: { headers: { "x-ratelimit-remaining": "9" } } }, "Resource not accessible by integration"), 0);
  assert.equal(limit({ status: 502, response: { headers: {} } }, "Server Error"), 0);
  assert.equal(limit({ errors: [{ type: "FORBIDDEN" }], headers }), 0);
});

test("a rate limit met while a head is written stops the pass and keeps the reset, whichever way GitHub reports it", async () => {
  const reset = Date.parse("2026-12-22T01:30:00Z");
  const headers = { "x-ratelimit-remaining": "0", "x-ratelimit-reset": String(reset / 1000) };
  for (const fields of [{ status: 403, response: { headers } }, { errors: [{ type: "RATE_LIMIT" }], headers }]) {
    const clock = serveClock();
    const triedAt = [];
    const pulls = { 1: graphNode({ number: 1, labels: ["hold"] }), 2: graphNode({ number: 2, labels: ["hold"] }) };
    const github = fakeGithub({ queue: Object.values(pulls), pulls });
    const create = github.rest.checks.create;
    github.rest.checks.create = async (params) => {
      triedAt.push(clock.minutes());
      if (clock.now() < reset) throw Object.assign(new Error("API rate limit exceeded"), fields);
      const blocked = "Blocked: On hold: remove the `hold` label to land";
      pulls[Number(params.head_sha[0])].commits.nodes[0].commit.statusCheckRollup.contexts.nodes.push(gateNode("COMPLETED", "FAILURE", blocked));
      return create(params);
    };
    await gate.serve({ github, context: finishedElsewhere, core: null, ...clock });
    assert.deepEqual(triedAt, [0, 30, 30]);
    assert.deepEqual(written(github), ["1:failure", "2:failure"]);
  }
});

test("901 review threads are all attributed when a person's open thread restarts the read, and 1,001 still wait", async () => {
  const mine = { __typename: "User", login: "someone" };
  for (const [total, state] of [[901, "success"], [1001, "pending"]]) {
    const pages = {};
    for (let page = 0, after = "null"; page * 100 < total; page += 1, after += "+") {
      const nodes = Array.from({ length: Math.min(100, total - page * 100) }, (_, index) => crThread({ isResolved: page + index > 0, author: mine }));
      pages[after] = [sha(5), nodes, (page + 1) * 100 < total, undefined, total];
    }
    const first = { totalCount: total, pageInfo: { hasNextPage: true, endCursor: "t1" }, nodes: pages.null[1].map(({ isResolved }) => ({ isResolved })) };
    const github = fakeGithub({ pulls: { 5: graphNode({ number: 5, reviewThreads: first }) }, threadPages: { 5: pages } });
    assert.equal(gate.evaluate(await gate.readPull(github, REPO, 5)).state, state, String(total));
    assert.equal(github.calls.filter(({ query }) => query.includes("headRefOid reviewThreads(")).length, 10);
  }
});

test("a low GraphQL budget pauses the sweep before it reads any PR, and it finishes the same look back after the reset", async () => {
  const clock = serveClock();
  const resetAt = clock.now() + 17 * 60_000;
  const old = graphNode({ number: 2, defaultLabels: ["vouch:trusted"], updatedAt: new Date(clock.now() - 24 * 60 * 60_000).toISOString(), contexts: [conventionsNode, greenGate()] });
  const readAt = [];
  const github = fakeGithub({ sweepPages: Array.from({ length: 4 }, () => ({ nodes: [old] })), pulls: { 2: old }, budget: () => ({ remaining: clock.now() < resetAt ? gate.BUDGET_RESERVE - 1 : 5000, resetAt: new Date(resetAt).toISOString() }) });
  const ask = github.graphql;
  github.graphql = async (query, variables) => {
    if (/p\d+: pullRequest\(/.test(query)) readAt.push(clock.minutes());
    return ask(query, variables);
  };
  await gate.serve({ github, context: { ...finishedElsewhere, eventName: "schedule" }, core: null, ...clock });
  assert.equal(readAt[0], 17);
  assert.deepEqual(written(github), ["2:failure"]);
});

test("a full look back that pauses for the budget keeps the three-day cutoff it started with", async () => {
  const clock = serveClock();
  const resetAt = clock.now() + 17 * 60_000;
  const cutoff = clock.now() - gate.SWEEP_DAYS * 24 * 60 * 60_000;
  const at = (number, minutes) => graphNode({ number, defaultLabels: ["vouch:trusted"], updatedAt: new Date(cutoff + minutes * 60_000).toISOString(), contexts: [conventionsNode, greenGate()] });
  const edge = at(2, 5);
  const older = at(3, -5);
  const github = fakeGithub({ sweepPages: Array.from({ length: 4 }, () => ({ nodes: [edge, older] })), pulls: { 2: edge, 3: older }, budget: () => ({ remaining: clock.now() < resetAt ? gate.BUDGET_RESERVE - 1 : 5000, resetAt: new Date(resetAt).toISOString() }) });
  await gate.serve({ github, context: { ...finishedElsewhere, eventName: "schedule" }, core: null, ...clock });
  assert.deepEqual(written(github), ["2:failure"]);
});

test("a used up GraphQL budget is waited out instead of asked every minute, and a reset past the run's end ends the run", async () => {
  for (const [resetMinutes, asks] of [[20, 2], [55, 1]]) {
    const clock = serveClock();
    const resetAt = clock.now() + resetMinutes * 60_000;
    let asked = 0;
    const github = fakeGithub({ queue: () => {
      asked += 1;
      if (clock.now() < resetAt) throw Object.assign(new Error("API rate limit already exceeded"), { errors: [{ type: "RATE_LIMIT" }], headers: { "x-ratelimit-reset": String(resetAt / 1000) } });
      return [];
    } });
    const done = gate.serve({ github, context: { ...finishedElsewhere, eventName: "schedule" }, core: null, ...clock });
    if (asks === 1) await assert.rejects(done, /rate limit/);
    else await done;
    assert.equal(asked, asks);
    assert.deepEqual(writes(github), []);
  }
});

const refusedUntil = (resetAt) => Object.assign(new Error("API rate limit already exceeded"), { errors: [{ type: "RATE_LIMIT" }], headers: { "x-ratelimit-remaining": "0", "x-ratelimit-reset": String(resetAt / 1000) } });
const refusing = (github, isRefused) => {
  const ask = github.graphql;
  github.graphql = async (query, variables) => {
    const resetAt = isRefused(query, variables);
    if (resetAt) throw refusedUntil(resetAt);
    return ask(query, variables);
  };
  return github;
};
const quietCore = () => {
  const lines = [];
  return { lines, info: (line) => lines.push(line), warning: (line) => lines.push(line) };
};
const isHeadLookup = (query) => query.includes("associatedPullRequests");
const isThreadLookup = (query) => query.includes("headRefOid reviewThreads(first:");

test("evaluate waits for a reset within its patience and then writes the real verdict, and a later reset or another failure is red at once", async () => {
  const event = { repo: REPO, eventName: "pull_request_target", payload: { pull_request: { number: 5, head: { sha: sha(5) } } } };
  const threads = { totalCount: 1, pageInfo: { hasNextPage: false, endCursor: null }, nodes: [{ isResolved: false }] };
  const threadPages = { 5: { null: [sha(5), [crThread({ author: { __typename: "User", login: "someone" } })], false, undefined, 1] } };
  for (const isLimited of [() => true, isThreadLookup]) {
    const clock = serveClock();
    const resetAt = clock.now() + 15 * 60_000;
    const github = refusing(fakeGithub({ pulls: { 5: graphNode({ number: 5, reviewThreads: threads }) }, threadPages }), (query) => isLimited(query) && clock.now() < resetAt && resetAt);
    await gate.runWhenAllowed({ github, context: event, core: quietCore(), clock: { ...clock, random: () => 0 } });
    assert.equal(clock.minutes(), 15);
    assert.deepEqual(written(github), ["5:in_progress", "5:success"]);
  }
  const clock = serveClock();
  const late = refusing(fakeGithub(), () => clock.now() + 40 * 60_000);
  await assert.rejects(gate.runWhenAllowed({ github: late, context: event, core: quietCore(), clock }), /used up until 01:40 UTC.*re-run the check/);
  assert.deepEqual([clock.minutes(), written(late)], [0, ["5:in_progress"]]);
  const down = fakeGithub({ pullError: new Error("Server Error") });
  await assert.rejects(gate.runWhenAllowed({ github: down, context: event, core: quietCore(), clock }), /Server Error/);
  assert.equal(clock.minutes(), 0);
});

test("evaluate's timeout leaves room for the wait, and every job checks out all the metadata code its script loads", () => {
  const { jobs } = YAML.parse(fs.readFileSync(path.join(WORKFLOWS, "pr-gate.yml"), "utf8"));
  assert.ok(jobs.evaluate["timeout-minutes"] * 60_000 >= PATIENCE_MS + 5 * 60_000);
  const root = path.resolve(__dirname, "..", "..");
  const loaded = (file, seen = new Set()) => {
    if (seen.has(file)) return seen;
    seen.add(file);
    for (const [, target] of fs.readFileSync(path.join(root, file), "utf8").matchAll(/require\("(\.[^"]+)"\)/g)) loaded(path.join(path.dirname(file), target), seen);
    return seen;
  };
  const checked = [];
  for (const name of fs.readdirSync(WORKFLOWS).filter((file) => file.endsWith(".yml"))) {
    for (const [id, job] of Object.entries(YAML.parse(fs.readFileSync(path.join(WORKFLOWS, name), "utf8")).jobs || {})) {
      const sparse = (job.steps || []).map((step) => step.with?.["sparse-checkout"]).find(Boolean);
      if (!sparse) continue;
      const paths = sparse.trim().split("\n").map((line) => line.trim().replace(/^\/|\/$/g, ""));
      for (const step of job.steps) {
        for (const [, entry] of String(step.with?.script || "").matchAll(/GITHUB_WORKSPACE\}\/(\.github\/[\w/-]+\.cjs)/g)) {
          checked.push(`${name} ${id}`);
          for (const file of loaded(entry)) assert.ok(paths.some((kept) => file === kept || file.startsWith(`${kept}/`)), `${name} ${id} loads ${file} without checking it out`);
        }
      }
    }
  }
  for (const job of ["pr-gate.yml evaluate", "pr-gate.yml sweep", "pr-gate.yml labels", "maintenance.yml shepherd"]) assert.ok(checked.includes(job), job);
});

test("a dispatched head that met the limit is judged after the reset and leaves the run green, unless the reset is past the run's end", async () => {
  const dispatch = { repo: REPO, eventName: "workflow_dispatch", payload: {} };
  const threads = { totalCount: 1, pageInfo: { hasNextPage: false, endCursor: null }, nodes: [{ isResolved: false }] };
  const threadPages = { 5: { null: [sha(5), [crThread({ author: { __typename: "User", login: "someone" } })], false, undefined, 1] } };
  for (const isLimited of [() => true, isHeadLookup, isThreadLookup]) {
    for (const resetMinutes of [17, 55]) {
      const clock = serveClock();
      const resetAt = clock.now() + resetMinutes * 60_000;
      const github = refusing(fakeGithub({ pulls: { 5: graphNode({ number: 5, reviewThreads: threads }) }, threadPages }), (query) => isLimited(query) && clock.now() < resetAt && resetAt);
      const done = gate.serve({ github, context: dispatch, core: null, sha: sha(5), numbers: "5", ...clock });
      if (resetMinutes === 17) await done;
      else await assert.rejects(done, /rate limit/);
      assert.deepEqual(written(github), resetMinutes === 17 ? ["5:in_progress", "5:success"] : ["5:in_progress"]);
      assert.equal(clock.minutes(), resetMinutes === 17 ? 17 : 0);
    }
  }
});

test("a limit met after a complete pass leaves the rest to the next run with a warning, while any other failure stays red", async () => {
  for (const [refusal, red] of [[(resetAt) => refusedUntil(resetAt), false], [() => new Error("Server Error"), true]]) {
    const clock = serveClock();
    const resetAt = clock.now() + 57 * 60_000;
    const stuck = graphNode({ number: 1, contexts: [conventionsNode, coderabbitNode, runningNode, waitingGate()] });
    const github = fakeGithub({ queue: () => {
      if (clock.minutes() >= 40) throw refusal(resetAt);
      return [stuck];
    }, pulls: { 1: stuck } });
    const core = quietCore();
    const done = gate.serve({ github, context: { ...finishedElsewhere, eventName: "schedule" }, core, ...clock });
    if (red) await assert.rejects(done, /Server Error/);
    else await done;
    assert.equal(clock.minutes(), red ? 50 : 40);
    assert.equal(core.lines.some((line) => /until 01:57 UTC/.test(line)), !red);
  }
});

const refusedOverRest = (resetAt) => Object.assign(new Error("API rate limit exceeded"), { status: 403, response: { headers: { "x-ratelimit-remaining": "0", "x-ratelimit-reset": String(resetAt / 1000) } } });

test("a dispatched head is judged again at its own reset, though the sweep still waits for a later one", async () => {
  const clock = serveClock();
  const [writesAt, readsAt] = [10, 55].map((minutes) => clock.now() + minutes * 60_000);
  const github = fakeGithub({ pulls: { 5: graphNode({ number: 5 }) }, budget: () => ({ remaining: gate.BUDGET_RESERVE - 1, resetAt: new Date(readsAt).toISOString() }) });
  const create = github.rest.checks.create;
  github.rest.checks.create = async (params) => {
    if (clock.now() < writesAt) throw refusedOverRest(writesAt);
    return create(params);
  };
  await gate.serve({ github, context: { repo: REPO, eventName: "workflow_dispatch", payload: {} }, core: null, sha: sha(5), numbers: "5", ...clock });
  assert.deepEqual(written(github), ["5:success"]);
  assert.equal(clock.minutes(), 10);
});

test("a server error stays red through a later limit or a paused pass, until a complete pass recovers from it", async () => {
  for (const [passes, red] of [[["ok", "error", "limit"], true], [["ok", "error", "paused"], true], [["ok", "error", "ok", "limit"], false], [["ok", "limit"], false]]) {
    const clock = serveClock();
    const resetAt = clock.now() + 55 * 60_000;
    const stuck = graphNode({ number: 1, contexts: [conventionsNode, coderabbitNode, runningNode, waitingGate()] });
    let pass = "";
    const github = fakeGithub({ queue: () => {
      pass = passes.shift();
      if (pass === "error") throw new Error("Server Error");
      if (pass === "limit") throw refusedUntil(resetAt);
      return [stuck];
    }, pulls: { 1: stuck }, budget: () => ({ remaining: pass === "paused" ? gate.BUDGET_RESERVE - 1 : 5000, resetAt: new Date(resetAt).toISOString() }) });
    const name = passes.join(", ");
    const done = gate.serve({ github, context: { ...finishedElsewhere, eventName: "schedule" }, core: null, ...clock });
    if (red) await assert.rejects(done, /Server Error/, name);
    else await done;
    assert.deepEqual(passes, [], name);
  }
});

test("a limit met before any complete pass stays red through a pass that pauses past the run's end", async () => {
  const clock = serveClock();
  const [refusedTo, pausedTo] = [10, 70].map((minutes) => clock.now() + minutes * 60_000);
  let passes = 0;
  const github = fakeGithub({ queue: () => {
    passes += 1;
    if (clock.now() < refusedTo) throw refusedUntil(refusedTo);
    return [];
  }, budget: () => ({ remaining: gate.BUDGET_RESERVE - 1, resetAt: new Date(pausedTo).toISOString() }) });
  await assert.rejects(gate.serve({ github, context: { ...finishedElsewhere, eventName: "schedule" }, core: null, ...clock }), /rate limit/);
  assert.deepEqual([passes, clock.minutes()], [2, 10]);
});

test("evaluate waits when GitHub refuses the UI diff over REST, and any other failure there only leaves it unknown", async () => {
  const event = { repo: REPO, eventName: "pull_request_target", payload: { pull_request: { number: 5, head: { sha: sha(5) } } } };
  const pull = graphNode({ number: 5, files: [UI_FILE], bodyHTML: `<p>Closes #12</p><video src="${PRIVATE_VIDEO}"></video>` });
  const patch = { filename: UI_FILE, patch: "@@ -1 +1 @@\n-    .px(px(8.0))\n+    .px(px(10.0))", changes: 2, additions: 1, deletions: 1 };
  for (const [problem, minutes, verdicts] of [[refusedOverRest, 15, ["5:in_progress", "5:success"]], [() => Object.assign(new Error("Server Error"), { status: 502 }), 0, ["5:in_progress"]]]) {
    const clock = serveClock();
    const resetAt = clock.now() + 15 * 60_000;
    const github = fakeGithub({ pulls: { 5: pull }, prFiles: { 5: () => {
      if (clock.now() < resetAt) throw problem(resetAt);
      return { data: [patch] };
    } } });
    await gate.runWhenAllowed({ github, context: event, core: quietCore(), clock: { ...clock, random: () => 0 } });
    assert.deepEqual([clock.minutes(), written(github)], [minutes, verdicts]);
  }
});

test("whichever pull request workflow finishes last, the next pass sees it, with no list of workflows to keep in pr-gate.yml", async () => {
  const names = fs.readdirSync(WORKFLOWS).filter((name) => name.endsWith(".yml") && name !== "pr-gate.yml").map((name) => YAML.parse(fs.readFileSync(path.join(WORKFLOWS, name), "utf8"))).filter((doc) => doc.on && (typeof doc.on === "string" ? [doc.on] : Array.isArray(doc.on) ? doc.on : Object.keys(doc.on)).some((event) => event === "pull_request" || event === "pull_request_target")).map((doc) => doc.name);
  for (const name of ["CI", "Engine CI", "Formal verification"]) assert.ok(names.includes(name), name);
  for (const name of names.filter((item) => item !== gate.ANCHOR_WORKFLOW)) {
    const suite = { databaseId: 70, status: "IN_PROGRESS", conclusion: null, app: { slug: "github-actions" }, workflowRun: { databaseId: 700, event: "pull_request", workflow: { name } } };
    const pull = graphNode({ number: 1, suites: [suite], contexts: [conventionsNode, coderabbitNode, gateNode("IN_PROGRESS", null, `Waiting: Running: ${name} (starting)`)] });
    const github = fakeGithub({ queue: () => [pull], pulls: { 1: pull } });
    const judged = new Map();
    const pass = () => gate.sweep(github, REPO, null, { autoMerge: false, judged, write: (head, numbers) => gate.gateHead(github, REPO, head, numbers, null) });
    assert.deepEqual([(await pass()).waiting, writes(github).length, judged.size], [true, 0, 1], name);
    Object.assign(suite, { status: "COMPLETED", conclusion: "SUCCESS" });
    await pass();
    assert.deepEqual(writes(github).map(({ params }) => params.conclusion), ["success"], name);
  }
});

test("101 to 200 checks are read in one query, and a tail from another head or one with a gap is not trusted", async () => {
  const checks = Array.from({ length: 150 }, (_, index) => ({ ...failedNode, databaseId: 1000 + index, name: `job ${index}`, conclusion: index === 149 ? "FAILURE" : "SUCCESS" }));
  const node = (oid, totalCount) => ({ ...graphNode({ number: 1, hasNextPage: true, contexts: checks.slice(0, 100) }), tail: { nodes: [{ commit: { oid, statusCheckRollup: { contexts: { totalCount, nodes: checks.slice(50) } } } }] } });
  const joined = gate.pullFromSweepNode(node(sha(1), 150));
  assert.deepEqual(joined.contexts.map(({ id }) => id), checks.map(({ databaseId }) => databaseId));
  assert.equal(gate.pullFromSweepNode(node(sha(2), 150)), null);
  assert.equal(gate.pullFromSweepNode(node(sha(1), 201)), null);
  const github = fakeGithub({ pulls: { 1: node(sha(1), 150) } });
  assert.equal((await gate.readPullContexts(github, REPO, 1)).contexts.length, 150);
  assert.equal(github.calls.length, 1);
});

test("who opened an unresolved thread is asked only once CodeRabbit's check passed, and only CodeRabbit's own block", async () => {
  const open = { totalCount: 1, pageInfo: { hasNextPage: false, endCursor: null }, nodes: [{ isResolved: false }] };
  const verdictFor = async (author, contexts, options = {}) => {
    const github = fakeGithub({ pulls: { 5: graphNode({ number: 5, reviewThreads: open, contexts, ...options.pull }) }, threadPages: { 5: { null: [sha(5), [crThread({ author })], false, undefined, 1] } }, threadError: options.threadError });
    const verdict = gate.evaluate(await gate.readPull(github, REPO, 5));
    return [verdict.state, github.calls.filter(({ query }) => query.includes("headRefOid reviewThreads(")).length];
  };
  const reviewed = [conventionsNode, coderabbitNode];
  assert.deepEqual(await verdictFor(CODERABBIT_BOT, reviewed), ["failure", 1]);
  assert.deepEqual(await verdictFor({ __typename: "User", login: "someone" }, reviewed), ["success", 1]);
  assert.deepEqual(await verdictFor(CODERABBIT_BOT, reviewed, { threadError: new Error("Server Error") }), ["pending", 1]);
  assert.deepEqual(await verdictFor(CODERABBIT_BOT, [conventionsNode]), ["pending", 0]);
  assert.deepEqual(await verdictFor(CODERABBIT_BOT, reviewed, { pull: { labels: [gate.AI_REVIEW_WAIVED] } }), ["success", 0]);
});

test("a PR with more than 100 review threads paginates remaining pages before deciding CodeRabbit completeness", async () => {
  const resolvedPage = Array.from({ length: 100 }, () => crThread({ isResolved: true }));
  const firstPage = { totalCount: 101, pageInfo: { hasNextPage: true, endCursor: "t1" }, nodes: resolvedPage };

  const allResolved = fakeGithub({
    pulls: { 5: graphNode({ number: 5, reviewThreads: firstPage }) },
    threadPages: { 5: { t1: [sha(5), [crThread({ isResolved: true })], false, undefined, 101] } },
  });
  await gate.gateHead(allResolved, REPO, sha(5), [5], null);
  assert.equal(writes(allResolved)[0].params.conclusion, "success");

  const unresolvedOnPage2 = fakeGithub({
    pulls: { 6: graphNode({ number: 6, reviewThreads: firstPage }) },
    threadPages: { 6: { t1: [sha(6), [crThread({ isResolved: false })], false, undefined, 101] } },
  });
  await gate.gateHead(unresolvedOnPage2, REPO, sha(6), [6], null);
  assert.equal(writes(unresolvedOnPage2)[0].params.conclusion, "failure");
  assert.match(writes(unresolvedOnPage2)[0].params.output.summary, /CodeRabbit left 1 unresolved review thread/);

  const pageError = fakeGithub({
    pulls: { 7: graphNode({ number: 7, reviewThreads: firstPage }) },
    threadError: Object.assign(new Error("Server Error"), { status: 502 }),
  });
  await gate.gateHead(pageError, REPO, sha(7), [7], null);
  assert.equal(writes(pageError)[0].params.status, "in_progress");
  assert.match(writes(pageError)[0].params.output.title, /^Waiting: CodeRabbit hasn't finished reviewing this head/);

  const movedHead = fakeGithub({
    pulls: { 8: graphNode({ number: 8, reviewThreads: firstPage }) },
    threadPages: { 8: { t1: [sha(9), [crThread({ isResolved: true })], false, undefined, 101] } },
  });
  await gate.gateHead(movedHead, REPO, sha(8), [8], null);
  assert.equal(writes(movedHead)[0].params.status, "in_progress");

  const countChanged = fakeGithub({
    pulls: { 9: graphNode({ number: 9, reviewThreads: firstPage }) },
    threadPages: { 9: { t1: [sha(9), [crThread({ isResolved: true })], false, undefined, 102] } },
  });
  await gate.gateHead(countChanged, REPO, sha(9), [9], null);
  assert.equal(writes(countChanged)[0].params.status, "in_progress");
});

test("an all-skipped labeled run never hides an earlier failed, running, or draft suite of the same pull_request workflow", () => {
  const skippedSuite = (id, workflow) => ({ id, app: "github-actions", workflow, event: "pull_request", hasRun: true, status: "COMPLETED", conclusion: "SKIPPED" });
  const skippedJobs = (suiteId, workflow) => [
    run(workflow, "gate", { id: suiteId * 10 + 1, suiteId, conclusion: "SKIPPED" }),
    run(workflow, "identity", { id: suiteId * 10 + 2, suiteId, conclusion: "SKIPPED" }),
    run(workflow, "Windows Desktop (x64)", { id: suiteId * 10 + 3, suiteId, conclusion: "SKIPPED" }),
  ];

  const failedRun = [
    run("Windows", "identity", { id: 101, suiteId: 10, conclusion: "SUCCESS" }),
    run("Windows", "Windows Desktop (x64)", { id: 102, suiteId: 10, conclusion: "FAILURE" }),
  ];
  const failedSuites = [
    { id: 10, app: "github-actions", workflow: "Windows", event: "pull_request", hasRun: true, status: "COMPLETED", conclusion: "FAILURE" },
    skippedSuite(20, "Windows"),
  ];
  const failedVerdict = evalGate({ contexts: [...green(), ...failedRun, ...skippedJobs(20, "Windows")], suites: failedSuites });
  assert.equal(failedVerdict.state, "failure");
  assert.match(failedVerdict.reasons.join("\n"), /Windows Desktop \(x64\)/);

  const runningSuites = [
    { id: 10, app: "github-actions", workflow: "Windows", event: "pull_request", hasRun: true, status: "IN_PROGRESS", conclusion: "" },
    skippedSuite(20, "Windows"),
  ];
  const runningVerdict = evalGate({ contexts: [...green(), ...skippedJobs(20, "Windows")], suites: runningSuites });
  assert.equal(runningVerdict.state, "pending");
  assert.match(runningVerdict.reasons.join("\n"), /Windows \(starting\)/);

  const draftContexts = [run("Windows", "identity (draft)", { id: 101, suiteId: 10, conclusion: "SUCCESS" })];
  const draftSuites = [
    { id: 10, app: "github-actions", workflow: "Windows", event: "pull_request", hasRun: true, status: "COMPLETED", conclusion: "SUCCESS" },
    skippedSuite(20, "Windows"),
  ];
  const draftVerdict = evalGate({ contexts: [...green(), ...draftContexts, ...skippedJobs(20, "Windows")], suites: draftSuites });
  assert.equal(draftVerdict.state, "pending");
  assert.match(draftVerdict.reasons.join("\n"), /Ran only as a draft: Windows/);

  const rerun = [
    run("Windows", "identity", { id: 301, suiteId: 30, conclusion: "SUCCESS" }),
    run("Windows", "Windows Desktop (x64)", { id: 302, suiteId: 30, conclusion: "SUCCESS" }),
  ];
  const rerunSuites = [
    ...failedSuites,
    { id: 30, app: "github-actions", workflow: "Windows", event: "pull_request", hasRun: true, status: "COMPLETED", conclusion: "SUCCESS" },
  ];
  const rerunVerdict = evalGate({ contexts: [...green(), ...failedRun, ...skippedJobs(20, "Windows"), ...rerun], suites: rerunSuites });
  assert.equal(rerunVerdict.state, "success");

  const onlySkippedAnchor = [conventions({ id: 501, suiteId: 50, conclusion: "SKIPPED" })];
  const anchorVerdict = evalGate({ contexts: onlySkippedAnchor, suites: [skippedSuite(50, gate.ANCHOR_WORKFLOW)] });
  assert.equal(anchorVerdict.state, "failure");
  assert.match(anchorVerdict.reasons.join("\n"), /CI didn't run/);
});

test("every scripts path named in land hints exists in the repository", () => {
  const repo = path.resolve(__dirname, "..", "..");
  const sources = fs.readdirSync(__dirname).filter((file) => file.endsWith(".cjs") && !file.endsWith(".test.cjs"));
  let checked = 0;
  for (const file of sources) {
    const text = fs.readFileSync(path.join(__dirname, file), "utf8");
    for (const match of text.matchAll(/`((?:scripts\/)[A-Za-z0-9._/-]+)/g)) {
      checked += 1;
      assert.ok(fs.existsSync(path.join(repo, match[1])), `${file} names missing ${match[1]}`);
    }
  }
  assert.ok(checked >= 3, `expected at least 3 land script hints, found ${checked}`);
});

test("only a listed human's current-head approval substitutes for the UI label", () => {
  assert.match(gate.QUERIES.PULL_QUERY, /latestOpinionatedReviews\(first: 100\)/);
  assert.match(gate.QUERIES.QUEUE_QUERY, /latestOpinionatedReviews/);
  for (const login of ["mantrakp04", "ShivamHwp", "araeyn", "someone"]) {
    for (const state of ["APPROVED", "CHANGES_REQUESTED", "DISMISSED", "COMMENTED"]) {
      for (const oid of [sha(1), sha(2)]) {
        const node = graphNode({ number: 1, files: [UI_FILE] });
        node.latestOpinionatedReviews = { nodes: [null, { author: { login, __typename: "User" }, state, commit: { oid } }] };
        const approved = login !== "someone" && oid === sha(1) && state === "APPROVED";
        assert.equal(gate.uiSurfaceFacts(node).state, approved ? "approved" : "lookup");
        node.latestOpinionatedReviews.nodes[1].author.__typename = "Bot";
        assert.equal(gate.uiSurfaceFacts(node).state, "lookup");
      }
    }
  }
});

test("Land reads blobs only for suspect patches and uses the merge base for old lines", async () => {
  const filename = "crates/ui/src/window/frozen_page.rs";
  const patch = "@@ -4,0 +5 @@ fn probe() {\n+    div().rounded_full()";
  const content = '#[cfg(all(test, unix))]\nmod probes {\n    fn probe() {\n\n    div().rounded_full()\n    }\n}';
  const beforeContent = content.replace("    div().rounded_full()\n", "");
  const split = { filename, status: "modified", additions: 1, deletions: 4000, changes: 4001 };
  const moved = { filename: UI_FILE, status: "added", patch: "+div().rounded_full()" };
  for (const [files, before, after, expected] of [
    [[{ filename, patch }], beforeContent, content, "clean"],
    [[{ filename, patch }], "", "fn draw() {\n\n\n\ndiv().rounded_full()\n}", "needs_approval"],
    [[split, moved], "div().rounded_full()", "mod parts;", "clean"],
    [[split, moved], "div().rounded_full()", "mod parts;\nsvg()", "needs_approval"],
    [[split, moved], null, "mod parts;", "unknown"],
    [[{ filename, patch: "+div().size_full()" }], "", "", "clean"],
  ]) {
    const github = fakeGithub({ pulls: { 1: graphNode({ files: [filename] }) }, prFiles: { 1: files } });
    github.rest.repos = { ...github.rest.repos, compareCommitsWithBasehead: async () => ({ data: { merge_base_commit: { sha: sha(7) } } }) };
    const answer = github.graphql;
    let reads = 0;
    github.graphql = async (query, variables) => {
      if (!query.includes("object(expression:")) return answer(query, variables);
      reads++;
      const repository = {};
      for (const [, alias, key] of query.matchAll(/(\w+): object\(expression: \$(\w+)\)/g)) {
        const expression = variables[key];
        assert.ok(expression.startsWith(sha(7) + ":") || expression.startsWith(sha(1) + ":"));
        repository[alias] = { text: expression.endsWith(UI_FILE) ? "div().rounded_full()" : expression.startsWith(sha(7)) ? before : after };
      }
      return { repository };
    };
    const cache = {};
    const result = await gate.readPull(github, REPO, 1, undefined, undefined, cache);
    assert.equal(result.uiSurface.state, expected);
    assert.equal(reads, files[0].patch === "+div().size_full()" ? 0 : 1);
    if (expected === "unknown") assert.deepEqual(cache, {});
  }
});

test("one bounded blob query prioritizes missing patches and leaves unread splits pending", async () => {
  const files = Array.from({ length: 20 }, (_, i) => ({
    filename: `crates/ui/src/settings/pane${i}.rs`, patch: "+let value = 0;", changes: 1, additions: 1, deletions: 0,
  }));
  const previous = 'crates/ui/src/settings/old"pane.rs';
  files.push({ filename: UI_FILE, previous_filename: previous, status: "renamed", changes: 4000, additions: 1, deletions: 3999 });
  const github = fakeGithub({
    pulls: { 1: graphNode({ files: files.map((file) => file.filename) }) },
    prFiles: { 1: files },
    uiBlobs: { blob0: { text: "svg()", isTruncated: true }, blob1: { text: "" } },
  });
  const cache = {};
  const pull = await gate.readPull(github, REPO, 1, undefined, undefined, cache);
  const queries = github.calls.filter((call) => call.query?.includes("object(expression:"));
  assert.equal(queries.length, 1);
  const [{ query, variables }] = queries;
  assert.equal(queryCost(query), 1);
  assert.equal((query.match(/object\(expression:/g) || []).length, 13);
  assert.equal(query.includes(previous), false);
  assert.equal(variables.file0, sha(9) + ":" + previous);
  assert.equal(variables.file1, sha(1) + ":" + UI_FILE);
  assert.equal(pull.uiSurface.state, "unknown");
  assert.deepEqual(cache, {});
});

test("a review clears cached UI findings only on that head and never substitutes for proof", async () => {
  const node = graphNode({ files: [UI_FILE] });
  const review = { state: "APPROVED", author: { __typename: "User", login: "shivamhwp" }, commit: { oid: node.headRefOid } };
  node.latestOpinionatedReviews = { nodes: [review] };
  const github = fakeGithub({ pulls: { 1: node } });
  const cache = { [`1:${node.headRefOid}:${node.baseRefOid}`]: { state: "needs_approval", files: [UI_FILE] } };
  const read = () => gate.readPull(github, REPO, 1, undefined, undefined, cache);
  const approved = await read();
  assert.equal(approved.uiSurface.state, "approved");
  assert.equal(gate.evaluate(approved).state, "failure");
  review.state = "DISMISSED";
  assert.equal((await read()).uiSurface.state, "needs_approval");
  review.state = "APPROVED";
  review.commit.oid = sha(2);
  assert.equal((await read()).uiSurface.state, "needs_approval");
  assert.equal(github.calls.filter((call) => call.kind === "listFiles").length, 0);
});

test("UI approval follows later review pages before reading the cached verdict", async () => {
  const node = graphNode({ files: [UI_FILE] });
  const page = (endCursor, nodes = []) => ({ nodes, pageInfo: { hasNextPage: Boolean(endCursor), endCursor } });
  node.latestOpinionatedReviews = page("one", Array(100).fill({ state: "COMMENTED" }));
  const review = { state: "APPROVED", author: { __typename: "User", login: "araeyn" }, commit: { oid: node.headRefOid } };
  const cache = { [`1:${node.headRefOid}:${node.baseRefOid}`]: { state: "needs_approval", files: [UI_FILE] } };
  for (const [scenario, expected] of [
    ["approved", "approved"], ["absent", "needs_approval"], ["moved", "unknown"],
    ["error", "unknown"], ["loop", "unknown"], ["missing", "unknown"],
  ]) {
    const github = fakeGithub({ pulls: { 1: node } });
    const answer = github.graphql;
    const cursors = [];
    github.graphql = async (query, vars) => {
      if (!query.includes("latestOpinionatedReviews(first: 100, after:")) return answer(query, vars);
      cursors.push(vars.after);
      assert.equal(queryCost(query), 1);
      if (scenario === "error") throw new Error("reviews unavailable");
      const next = vars.after === "one" ? page(scenario === "loop" ? "one" : "two")
        : page("three", [review]);
      if (scenario === "absent" && vars.after === "two") return { repository: { pullRequest: { ...node, latestOpinionatedReviews: page(null) } } };
      return { repository: { pullRequest: {
        headRefOid: scenario === "moved" ? sha(2) : node.headRefOid,
        latestOpinionatedReviews: scenario === "missing" ? null : next,
      } } };
    };
    const result = await gate.readPull(github, REPO, 1, undefined, undefined, cache);
    assert.equal(result.uiSurface.state, expected, scenario);
    assert.deepEqual(cursors, ["approved", "absent"].includes(scenario) ? ["one", "two"] : ["one"]);
  }
  assert.match(gate.QUERIES.PULL_QUERY, /latestOpinionatedReviews\(first: 100\)\s*\{\s*pageInfo/);
});
