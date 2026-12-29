const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { PATIENCE_MS, SPREAD_MS, msUntilAllowed, waitForTheLimit } = require("./quota.cjs");

const START = Date.UTC(2026, 11, 25, 14, 43, 0);
const minutes = (count) => count * 60_000;
const usedUp = (resetAt) => Object.assign(new Error("API rate limit already exceeded for site ID installation."), {
  errors: [{ type: "RATE_LIMIT", code: "graphql_rate_limit" }],
  headers: { "x-ratelimit-remaining": "0", "x-ratelimit-reset": String(resetAt / 1000) },
});

function clock() {
  let at = START;
  const waits = [];
  const said = [];
  return { waits, said, options: { now: () => at, sleep: async (ms) => { waits.push(ms); at += ms; }, random: () => 0.5, log: (line) => said.push(line) }, passed: () => at - START };
}

function answering(...answers) {
  const ask = async () => {
    ask.calls += 1;
    const answer = answers.shift();
    if (answer instanceof Error) throw answer;
    return answer;
  };
  ask.calls = 0;
  return ask;
}

test("a used-up GraphQL limit is waited out until its reset, and the answer comes back", async () => {
  const time = clock();
  const ask = answering(usedUp(START + minutes(15)), "answer");
  assert.equal(await waitForTheLimit(time.options)(ask), "answer");
  assert.deepEqual(time.waits, [minutes(15) + SPREAD_MS / 2]);
  assert.match(time.said[0], /used up until 14:58 UTC; trying again in 910 s/);
});

test("an answer or another problem passes straight through", async () => {
  const time = clock();
  assert.equal(await waitForTheLimit(time.options)(answering("answer")), "answer");
  const denied = Object.assign(new Error("Resource not accessible by integration"), { status: 403, headers: { "x-ratelimit-remaining": "812", "x-ratelimit-reset": "1798210685" } });
  for (const problem of [denied, Object.assign(new Error("Bad gateway"), { status: 502 }), Object.assign(new Error("no such field"), { errors: [{ type: "undefinedField" }] }), new TypeError("fetch failed")]) {
    const ask = answering(problem, "never");
    await assert.rejects(waitForTheLimit(time.options)(ask), (thrown) => thrown === problem);
    assert.equal(ask.calls, 1);
  }
  assert.deepEqual(time.waits, []);
});

test("a reset further away than the check waits fails at once and says when to re-run", async () => {
  const time = clock();
  const ask = answering(usedUp(START + minutes(21)), "never");
  await assert.rejects(waitForTheLimit(time.options)(ask), /used up until 15:04 UTC, longer than this check waits.*re-run the check after that/);
  assert.equal(ask.calls, 1);
  assert.deepEqual(time.waits, []);
});

test("a limit that never lifts ends within the patience, with waits that grow", async () => {
  const time = clock();
  await assert.rejects(waitForTheLimit(time.options)(async () => { throw usedUp(START - minutes(1)); }), /longer than this check waits/);
  assert.ok(time.passed() <= PATIENCE_MS);
  assert.ok(time.waits.length > 3 && time.waits.length < 12, `${time.waits.length} tries`);
  assert.deepEqual([...time.waits].sort((a, b) => a - b), time.waits);
});

test("all questions of one check share its patience", async () => {
  const time = clock();
  const waiting = waitForTheLimit(time.options);
  assert.equal(await waiting(answering(usedUp(START + minutes(12)), "first")), "first");
  await assert.rejects(waiting(answering(usedUp(START + minutes(25)), "never")), /longer than this check waits/);
  assert.equal(time.waits.length, 1);
});

test("each kind of refusal gives the wait GitHub asks for", () => {
  const refused = (status, message, headers) => Object.assign(new Error(message), { status, response: { headers } });
  const reset = { "x-ratelimit-remaining": "0", "x-ratelimit-reset": String((START + minutes(3)) / 1000) };
  assert.equal(msUntilAllowed(refused(403, "API rate limit exceeded", reset), START), minutes(3));
  assert.equal(msUntilAllowed(refused(429, "secondary rate limit", { "retry-after": "30" }), START), 30_000);
  assert.equal(msUntilAllowed(refused(403, "You have exceeded a secondary rate limit", { "x-ratelimit-remaining": "812", "x-ratelimit-reset": String((START + minutes(40)) / 1000) }), START), 60_000, "the hourly reset says nothing about a secondary limit");
  assert.equal(msUntilAllowed(Object.assign(new Error("limited"), { errors: [{ type: "RATE_LIMITED" }], headers: new Headers(reset) }), START), minutes(3));
  assert.equal(msUntilAllowed(Object.assign(new Error("limited"), { errors: [{ type: "RATE_LIMIT" }] }), START), 60_000);
});

test("the jobs that wait have time for it", () => {
  const { requirePackage } = require("../../scripts/lib/packages.cjs");
  const YAML = requirePackage("yaml");
  const jobs = (file) => YAML.parse(fs.readFileSync(path.join(__dirname, "../workflows", file), "utf8")).jobs;
  const patience = PATIENCE_MS / 60_000;
  const { cla, "cla-comment": comment } = jobs("cla.yml");
  for (const job of [cla, comment]) assert.ok(job["timeout-minutes"] >= patience + 5);
  const { conventions } = jobs("conventions.yml");
  const waiting = conventions.steps.find((step) => step.run?.includes("parity-open-issues.mjs"));
  assert.ok(waiting["timeout-minutes"] >= patience + 1);
  const others = conventions.steps.filter((step) => step !== waiting && / --test |scripts\/ci\/select-root-tests\.mjs --files /.test(step.run ?? ""));
  assert.equal(others.length, 2);
  for (const step of others) assert.ok(step["timeout-minutes"] <= 5, "a hung test still ends as soon as before");
  assert.ok(conventions["timeout-minutes"] >= waiting["timeout-minutes"] + 5);
});
