import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { chmodSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import test from "node:test";
import { cacheOf, writeJson, pr, fixture } from "./ci-status-fixtures.mjs";

test("while GitHub's API limit is spent, a wait keeps waiting instead of falling back, and a plain read says when to retry", (t) => {
  const { run, calls } = fixture(t);
  const waited = run(["--run", "900", "--wait", "--deadline", "0.8"], { FAKE_GH_DOWN: "1" });
  assert.equal(waited.status, 124, `a wait rides out the limit to its deadline, not exit 2: ${waited.stderr}`);
  const plain = run(["7"], { FAKE_GH_DOWN: "1" });
  assert.equal(plain.status, 2);
  assert.match(plain.stderr, /API limit is spent until \d\d:\d\d/);
  const graphql = calls().filter((line) => line.startsWith("api graphql")).length;
  assert.ok(graphql <= 2, `the poller paused instead of polling into the limit (${graphql} GraphQL calls)`);
});

test("a spent GraphQL limit leaves REST polling running: a run wait still sees its run finish", (t) => {
  const { run, setRuns, calls } = fixture(t);
  setRuns({ id: 900, path: ".github/workflows/agent-check.yml", status: "in_progress", conclusion: null, display_title: "x" });
  const first = run(["--run", "900"], { FAKE_GH_GRAPHQL_DOWN: "1" });
  assert.equal(first.status, 0, first.stderr);
  setRuns({ id: 900, path: ".github/workflows/agent-check.yml", status: "completed", conclusion: "success", display_title: "x" });
  const done = run(["--run", "900", "--wait", "--deadline", "30"], { FAKE_GH_GRAPHQL_DOWN: "1" });
  assert.equal(done.status, 0, done.stderr);
  assert.match(done.stdout, /run 900 success/);
  const graphql = calls().filter((line) => line.startsWith("api graphql")).length;
  assert.ok(graphql <= 1, `GraphQL is left alone once its limit is known spent (${graphql} calls)`);
  const pr = run(["7"], { FAKE_GH_GRAPHQL_DOWN: "1" });
  assert.equal(pr.status, 2);
  assert.match(pr.stderr, /API limit is spent until/);
});

test("a REST limit hit on one older run's lookup is ridden out, not answered with 2", (t) => {
  const { run } = fixture(t);
  const waited = run(["--run", "123", "--wait", "--deadline", "0.8"], { FAKE_GH_RUN_LIMIT: "1" });
  assert.equal(waited.status, 124, `a wait rides out the limit to its deadline, not exit 2: ${waited.stderr}`);
});

test("an answer to a request sent before the wait began doesn't count as fetched after it", async (t) => {
  const { env, run } = fixture(t);
  const cache = cacheOf(env);
  mkdirSync(cache, { recursive: true });
  const holder = spawn("python3", ["-c", "import fcntl, sys, time; f = open(sys.argv[1], 'a'); fcntl.flock(f, fcntl.LOCK_EX); print('held', flush=True); time.sleep(30)", join(cache, "poller.lock")], { stdio: ["ignore", "pipe", "ignore"] });
  t.after(() => holder.kill("SIGKILL"));
  await new Promise((resolve) => holder.stdout.once("data", resolve));
  const later = Date.now() / 1000 + 1;
  const old = { number: 7, branch: "branch-7", cross_repo: false, head: pr(7).headRefOid, rollup: "SUCCESS", counts: { success: 1 }, checks: [{ workflow: "CI", name: "build", state: "SUCCESS", at: "" }], head_seen_at: later - 600, requested_at: later - 600, detailed_at: later, fetched_at: later };
  writeJson(join(cache, "status.json"), { repo: "example/repo", fetched_at: later, errors: [], failed: [], poll: 1, runs: {}, prs: { 7: old } });
  const result = run(["--wait", "7", "--until", "green", "--deadline", "0.5"], { AC_CI_POLL: "600" });
  assert.equal(result.status, 124, "the answer to an old request isn't fresh for this wait");
});

test("the pause comes from GitHub's own refusal, never from rate_limit, and lasts 5 minutes at most", (t) => {
  const pausedUntil = (reset) => {
    const { env, run, calls } = fixture(t);
    assert.equal(run(["7"], { FAKE_GH_SPENT_UNTIL: String(reset) }).status, 2);
    assert.ok(!calls().some((line) => line.includes("rate_limit")), "rate_limit shows only one of GitHub's two counters");
    return JSON.parse(readFileSync(join(cacheOf(env), "status.json"), "utf8")).limited;
  };
  const started = Date.now() / 1000;
  const soon = Math.floor(started) + 200;
  assert.deepEqual(pausedUntil(soon), { graphql: soon, core: soon });
  const late = Object.values(pausedUntil(Math.floor(started) + 86_400));
  const ended = Date.now() / 1000;
  assert.equal(late.length, 2);
  for (const until of late) assert.ok(until >= started + 300 && until <= ended + 300, `pauses until ${until - started} s after the start`);
});

const DEBUG_OUTPUT = (body) => `* Request at 2026-12-27 15:24:35.623214 +0530 IST m=+0.012102876
* Request to https://api.github.com/repos/example/repo/actions/runs
> GET /repos/example/repo/actions/runs HTTP/1.1
> Host: api.github.com
> Accept: */*
> Authorization: token ████████████████████
> Content-Type: application/json; charset=utf-8
> Time-Zone: Asia/Kolkata
> User-Agent: GitHub CLI 2.106.1
> X-Github-Api-Version: 2022-11-28

< HTTP/2.0 403 Forbidden
< Content-Type: application/json

${JSON.stringify(body, null, 2)}

* Request took 600.125µs
`;

function threePolls(t, { headers = [], message, body = { message } }, extra = {}) {
  const { env, dir, run, calls } = fixture(t);
  const bin = join(dir, "bin");
  mkdirSync(bin);
  writeFileSync(join(dir, "debug"), DEBUG_OUTPUT(body));
  writeFileSync(join(dir, "answer"), ["HTTP/2.0 403 Forbidden", ...headers, "", JSON.stringify(body)].join("\r\n"));
  writeFileSync(join(dir, "error"), `gh: ${message}\n`);
  writeFileSync(
    join(bin, "gh"),
    `#!/bin/bash
echo "$*" >> "$FAKE_GH_LOG"
case "\${GH_DEBUG-unset}:$DEBUG" in unset:true | unset:1 | unset:yes | unset:api) debug=1 ;; unset:* | :* | 0:* | false:* | no:*) debug= ;; *) debug=1 ;; esac
[ -z "$debug" ] || cat "$FAKE_DIR/debug" >&2
cat "$FAKE_DIR/answer"
cat "$FAKE_DIR/error" >&2
exit 1
`,
  );
  chmodSync(join(bin, "gh"), 0o755);
  for (let poll = 0; poll < 3; poll++) assert.equal(run(["--serve"], { AC_CI_ONCE: "1", PATH: `${bin}:${env.PATH}`, ...extra }).status, 0);
  const { limited, errors } = JSON.parse(readFileSync(join(cacheOf(env), "status.json"), "utf8"));
  return { limited, errors, requests: calls().filter((line) => line.startsWith("api ")).length };
}

const resetIn = (seconds) => Math.floor(Date.now() / 1000) + seconds;
const spentHeaders = (reset) => ["X-Ratelimit-Remaining: 0", `X-Ratelimit-Reset: ${reset}`];

test("a spent limit pauses both APIs after one refusal each, also when gh is asked for debug output", (t) => {
  for (const debug of [{}, { GH_DEBUG: "api" }, { GH_DEBUG: "1" }, { GH_DEBUG: undefined, DEBUG: "api" }]) {
    const reset = resetIn(240);
    const primary = threePolls(t, { headers: spentHeaders(reset), message: "API rate limit exceeded for user ID 1. (HTTP 403)" }, debug);
    assert.deepEqual({ limited: primary.limited, requests: primary.requests }, { limited: { graphql: reset, core: reset }, requests: 2 }, JSON.stringify(debug));
    const secondary = threePolls(t, { message: "You have exceeded a secondary rate limit. (HTTP 403)" }, debug);
    assert.deepEqual({ paused: Object.keys(secondary.limited).sort(), requests: secondary.requests }, { paused: ["core", "graphql"], requests: 2 }, JSON.stringify(debug));
  }
});

test("GitHub's headers alone say that a limit is spent, whatever gh's error says", (t) => {
  const reset = resetIn(240);
  for (const message of ["Forbidden (HTTP 403)", `${"x".repeat(400)} API rate limit exceeded`]) {
    const { limited, requests } = threePolls(t, { headers: spentHeaders(reset), message });
    assert.deepEqual({ limited, requests }, { limited: { graphql: reset, core: reset }, requests: 2 });
  }
});

test("a refusal for another reason pauses nothing, even when its body talks about a rate limit", (t) => {
  const refused = { headers: ["X-Ratelimit-Remaining: 4000", `X-Ratelimit-Reset: ${resetIn(240)}`], message: "Resource not accessible (HTTP 403)", body: { message: "Resource not accessible", hint: "not the rate limit" } };
  for (const debug of [{}, { GH_DEBUG: "api" }]) {
    const { limited, errors, requests } = threePolls(t, refused, debug);
    assert.deepEqual({ limited, requests }, { limited: {}, requests: 6 });
    assert.match(errors[0], /^graphql: gh: Resource not accessible/, "the reader sees gh's own error, not its debug output");
  }
});
