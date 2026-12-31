import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import test from "node:test";
import { cacheOf, ciStatus, fixture, graphqlCalls, pr, until, writeJson } from "./ci-status-fixtures.mjs";

const passing = pr(7, { state: "SUCCESS", checks: [["build", "COMPLETED", "SUCCESS"]] });
const reads = [["7"], ["--run", "900"], ["--wait", "7", "--until", "green", "--deadline", "30"], ["--run", "900", "--wait", "--deadline", "30"], []];
const refused = /GitHub refused this sign-in/;
const cached = (env) => join(cacheOf(env), "status.json");

function serve(t, env, token) {
  const poller = spawn(ciStatus, ["--serve"], { env: { ...env, AC_CI_IDLE_EXIT: "60", GH_TOKEN: token }, stdio: "ignore" });
  t.after(() => poller.kill("SIGKILL"));
  return poller;
}

function read(t, env, args) {
  const reader = spawn(ciStatus, args, { env, stdio: ["ignore", "pipe", "pipe"] });
  const said = { text: "" };
  for (const stream of [reader.stdout, reader.stderr]) stream.on("data", (chunk) => (said.text += chunk));
  t.after(() => reader.kill("SIGKILL"));
  return { said, ended: new Promise((resolve) => reader.on("close", resolve)) };
}

for (const args of reads) test(`ci-status ${args.join(" ")} is answered although an expired sign-in started the poller`, async (t) => {
  const { env, setPrs, run } = fixture(t);
  setPrs(passing);
  const old = serve(t, env, "expired");
  await until(() => old.exitCode !== null || existsSync(cached(env)), 10_000, "the first poll");
  const result = run(args, { GH_TOKEN: "valid" });
  assert.equal(result.status, 0, result.stderr);
});

test("a poller whose sign-in expires exits and leaves the last good answer in place", async (t) => {
  const { env, dir } = fixture(t);
  const poller = serve(t, env, "first");
  await until(() => existsSync(cached(env)), 10_000, "a good poll");
  writeFileSync(join(dir, "expired-first"), "");
  await until(() => poller.exitCode !== null, 10_000, "the poller to exit");
  assert.equal(poller.exitCode, 3);
  const status = JSON.parse(readFileSync(cached(env), "utf8"));
  assert.deepEqual([status.errors, status.failed], [[], []]);
});

test("when the reader's sign-in is refused too, each read polls once and answers 2", (t) => {
  const { run, calls } = fixture(t);
  for (const args of reads) {
    const result = run(args, { GH_TOKEN: "expired", AC_CI_POLL: "60" });
    assert.equal(result.status, 2, `${args}: ${result.stderr}`);
    assert.match(result.stderr, refused);
  }
  assert.equal(graphqlCalls(calls()), reads.length);
});

test("ten refused readers at once poll at most once each", async (t) => {
  const { env, calls } = fixture(t);
  const readers = Array.from({ length: 10 }, () => read(t, { ...env, GH_TOKEN: "expired" }, ["--wait", "7", "--deadline", "40"]));
  for (const reader of readers) assert.equal(await reader.ended, 2, reader.said.text);
  assert.ok(graphqlCalls(calls()) <= readers.length, `${graphqlCalls(calls())} polls for ${readers.length} readers`);
});

test("a Mac with no sign-in at all is told so at once", (t) => {
  const { run } = fixture(t);
  const result = run(["7"], { FAKE_GH_DOWN: "1", FAKE_GH_DOWN_MESSAGE: "To get started with GitHub CLI, please run:  gh auth login" });
  assert.equal(result.status, 2, result.stdout);
  assert.match(result.stderr, refused);
});

test("a reader with an expired sign-in is still served by another sign-in's poller", async (t) => {
  const { env, run } = fixture(t);
  serve(t, env, "valid");
  await until(() => existsSync(cached(env)), 10_000, "a good poll");
  const result = run(["7"], { GH_TOKEN: "expired" });
  assert.equal(result.status, 0, result.stderr);
});

test("a wait outlives the expiry of the sign-in that started the poller", async (t) => {
  const { env, dir, setPrs, calls } = fixture(t);
  const poller = serve(t, env, "theirs");
  await until(() => existsSync(cached(env)), 10_000, "a good poll");
  const { said, ended } = read(t, { ...env, GH_TOKEN: "mine" }, ["--wait", "7", "--until", "green", "--deadline", "40"]);
  await until(() => graphqlCalls(calls()) >= 3, 20_000, "the wait to be under way");
  writeFileSync(join(dir, "expired-theirs"), "");
  await until(() => poller.exitCode !== null, 10_000, "the poller to exit");
  setPrs(passing);
  assert.equal(await ended, 0, said.text);
});

test("a wait whose own sign-in expires ends with 2 instead of running to its deadline", async (t) => {
  const { env, dir, calls } = fixture(t);
  const { said, ended } = read(t, { ...env, GH_TOKEN: "mine" }, ["--wait", "7", "--until", "green", "--deadline", "50"]);
  await until(() => graphqlCalls(calls()) >= 3, 20_000, "the wait to be under way");
  writeFileSync(join(dir, "expired-mine"), "");
  assert.equal(await ended, 2, said.text);
  assert.match(said.text, refused);
});

const trace = "* Request to https://api.github.com/graphql\n".repeat(20);
const down = (message, status = "") => ({ FAKE_GH_DOWN: "1", FAKE_GH_DOWN_MESSAGE: message, FAKE_GH_DOWN_STATUS: status });

for (const [name, answer] of [
  ["behind a long debug trace", down(`${trace}gh: Bad credentials (HTTP 401)`)],
  ["written as HTTP 401:", down("gh: HTTP 401: Bad credentials (https://api.github.com/graphql)")],
  ["named only by the status line", down(`${trace}gh: the request failed`, "401 Unauthorized")],
  ["with an incomplete status line", down("gh: Bad credentials (HTTP 401)", " ")],
  ["told only by exit code 4", { ...down("To use GitHub CLI in a GitHub Actions workflow, set the GH_TOKEN environment variable."), FAKE_GH_DOWN_EXIT: "4" }],
]) test(`a refused sign-in ${name} still ends the poller`, (t) => {
  const { env, run } = fixture(t);
  assert.equal(run(["--serve"], { AC_CI_ONCE: "1", ...answer }).status, 3);
  assert.equal(existsSync(cached(env)), false);
  const refusedRead = run(["7"], answer);
  assert.equal(refusedRead.status, 2, refusedRead.stdout);
  assert.match(refusedRead.stderr, refused);
});

test("an answered request never ends the poller, whatever its diagnostics mention", (t) => {
  const { run } = fixture(t);
  const failed = run(["--serve"], { AC_CI_ONCE: "1", ...down(`${trace}PR title: handle (HTTP 401) and gh auth login`, "502 Bad Gateway") });
  assert.equal(failed.status, 0, failed.stderr);
});

const halves = [
  { name: "GraphQL answers and REST is refused", refuse: "actions/runs", answered: [["7"], ["--wait", "7", "--until", "green", "--deadline", "30"], []], unanswered: [["--run", "900"], ["--run", "900", "--wait", "--deadline", "30"]] },
  { name: "REST answers and GraphQL is refused", refuse: "api graphql", answered: [["--run", "900"], ["--run", "900", "--wait", "--deadline", "30"]], unanswered: [["7"], ["--wait", "7", "--until", "green", "--deadline", "30"], []] },
];

function partly(t, refuse) {
  const made = fixture(t);
  made.setPrs(passing);
  made.setRuns({ id: 901, path: ".github/workflows/land.yml", status: "in_progress", conclusion: null });
  const watch = join(cacheOf(made.env), "watch");
  mkdirSync(watch, { recursive: true });
  for (const name of ["pr-7", "run-900"]) writeFileSync(join(watch, name), "");
  return { ...made, poll: (extra = {}) => made.run(["--serve"], { AC_CI_ONCE: "1", ...extra }), status: () => JSON.parse(readFileSync(cached(made.env), "utf8")), mixed: { FAKE_GH_REFUSE: refuse } };
}

for (const { name, refuse, answered, unanswered } of halves) {
  test(`when ${name}, a 401 with no quota left cannot pause the next reader's sign-in`, (t) => {
    const { poll, status, mixed, run } = partly(t, refuse);
    assert.equal(poll({ ...mixed, FAKE_GH_REFUSED_RESET: "99999999999" }).status, 3);
    assert.deepEqual(status().limited, {});
    const result = run(unanswered[0]);
    assert.equal(result.status, 0, result.stderr);
  });

  for (const args of answered) test(`when ${name}, ci-status ${args.join(" ")} still gets what was answered`, (t) => {
    const { run, mixed } = partly(t, refuse);
    const result = run(args, mixed);
    assert.equal(result.status, 0, result.stderr);
  });

  for (const args of unanswered) test(`when ${name}, ci-status ${args.join(" ")} is told its sign-in is refused`, (t) => {
    const { run, mixed } = partly(t, refuse);
    const result = run(args, mixed);
    assert.equal(result.status, 2, result.stdout);
    assert.match(result.stderr, refused);
  });

  for (const args of unanswered) test(`after a poll in which ${name}, ci-status ${args.join(" ")} starts its own poller and is answered`, (t) => {
    const { run, poll, mixed } = partly(t, refuse);
    assert.equal(poll(mixed).status, 3);
    const result = run(args);
    assert.equal(result.status, 0, result.stderr);
  });

  test(`a poll in which ${name} keeps the answers, publishes no error and doesn't count as a completed poll`, (t) => {
    const { poll, status, mixed } = partly(t, refuse);
    assert.equal(poll().status, 0);
    const before = status();
    assert.equal(poll(mixed).status, 3);
    const after = status();
    assert.deepEqual([after.errors, after.failed, after.poll], [[], [], before.poll]);
    const rest = refuse === "api graphql";
    assert.equal(after.prs["7"].fetched_at > before.prs["7"].fetched_at, !rest);
    assert.equal(after.runs["901"].fetched_at > before.runs["901"].fetched_at, rest);
    assert.equal(after.fetched_at > before.fetched_at, !rest);
  });
}

for (const { name, answers, paused } of [
  { name: "GraphQL is spent and REST is refused", answers: { FAKE_GH_GRAPHQL_DOWN: "1", FAKE_GH_REFUSE: "actions/runs" }, paused: null },
  { name: "GraphQL is spent and only a run lookup is refused", answers: { FAKE_GH_GRAPHQL_DOWN: "1", FAKE_GH_REFUSE: "actions/runs/" }, paused: ["graphql"] },
  { name: "GraphQL is refused and only a run lookup is spent", answers: { FAKE_GH_REFUSE: "api graphql", FAKE_GH_RUN_LIMIT: "1" }, paused: ["core"] },
]) test(`when ${name}, the poller ends and keeps the pause only beside an answer`, (t) => {
  const { env, poll, status } = partly(t, "");
  assert.equal(poll(answers).status, 3);
  if (!paused) return assert.equal(existsSync(cached(env)), false);
  assert.deepEqual(Object.keys(status().limited), paused);
  assert.doesNotMatch(status().errors.join(), /401/);
});

test("a first poll that is partly refused doesn't pass off the PR list as fetched", (t) => {
  const { poll, status } = partly(t, "api graphql");
  assert.equal(poll({ FAKE_GH_REFUSE: "api graphql" }).status, 3);
  assert.equal(status().fetched_at, 0);
});

test("a partly refused poll after a failed GraphQL poll doesn't pass off an empty PR list as fetched", (t) => {
  const { env, setPrs, run, poll, status } = partly(t, "api graphql");
  writeJson(env.FAKE_GRAPHQL, { message: "Server Error" });
  assert.equal(poll().status, 0);
  assert.deepEqual(status().failed, ["graphql"]);
  setPrs(passing);
  assert.equal(poll({ FAKE_GH_REFUSE: "api graphql" }).status, 3);
  const listed = run([]);
  assert.equal(listed.status, 0, listed.stderr);
  assert.match(listed.stdout, /; 1 PRs,[^]*^#7 /m);
  assert.match(run(["7"]).stdout, /^#7 PR 7/);
});

test("after any three polls, the PR list reads as fetched only when GraphQL's last answer or failure was an answer", (t) => {
  const { env } = fixture(t);
  const walk = `import importlib.machinery, importlib.util, itertools, sys
loader = importlib.machinery.SourceFileLoader("ci_status", sys.argv[1])
script = importlib.util.module_from_spec(importlib.util.spec_from_loader("ci_status", loader))
loader.exec_module(script)
outcome = {}
def answer(api, good):
    called = outcome[api]
    if called == "ok":
        return good
    raise script.Refused(called, limited=called == "spent", signed_out=called == "refused")
node = {"number": 7, "headRefOid": "a" * 40}
script.graphql = lambda text: answer("graphql", ({"rateLimit": {"cost": 1}, "recent": {"nodes": [node]}}, set()))
script.gh = lambda *args, **options: answer("rest", {"workflow_runs": [{"id": 901, "status": "in_progress"}]})
paths = script.Paths("example/repo")
walks = 0
for polls in itertools.product(itertools.product(("ok", "failed", "spent", "refused"), repeat=2), repeat=3):
    walks += 1
    cache, last = None, None
    for graphql, rest in polls:
        outcome.update(graphql=graphql, rest=rest)
        pausing = set(cache["limited"]) if cache else set()
        graphql = "failed" if "graphql" in pausing else graphql
        rest = "failed" if "core" in pausing else rest
        status, finished, signed_out = script.poll(paths, cache)
        assert signed_out == ("refused" in (graphql, rest)), polls
        assert (status is None) == (signed_out and "ok" not in (graphql, rest)), polls
        if status is None:
            continue
        cache = status
        spent = {api for api, called in (("graphql", graphql), ("core", rest)) if called == "spent"}
        assert set(cache["limited"]) == pausing | spent, (polls, cache)
        if graphql != "refused":
            last = graphql
        listed = bool(cache["fetched_at"]) and "graphql" not in cache["failed"]
        assert not listed or (last == "ok" and "7" in cache["prs"]), (polls, cache)
        assert listed or last != "ok", (polls, cache)
print(walks)`;
  const walked = spawnSync("python3", ["-c", walk, ciStatus], { env, encoding: "utf8", timeout: 60_000 });
  assert.equal(walked.status, 0, walked.stderr);
  assert.equal(walked.stdout.trim(), String(16 ** 3));
});

test("in every state of the lock and its own poller, a reader starts one only when none can be running and it wasn't refused", (t) => {
  const { env } = fixture(t);
  const walk = `import fcntl, importlib.machinery, importlib.util, os, sys
loader = importlib.machinery.SourceFileLoader("ci_status", sys.argv[1])
script = importlib.util.module_from_spec(importlib.util.spec_from_loader("ci_status", loader))
loader.exec_module(script)
class Child:
    def __init__(self, code):
        self.code = code
    def poll(self):
        return self.code
spawned = []
script.subprocess.Popen = lambda *args, **options: spawned.append(args) or Child(None)
paths = script.Paths("example/repo")
os.makedirs(paths.dir, exist_ok=True)
states = 0
for held in (False, True):
    for code in ("never started", None, 0, 2, -9, script.SIGNED_OUT):
        states += 1
        script.STARTED.clear()
        spawned.clear()
        if code != "never started":
            script.STARTED[paths.dir] = Child(code)
        with open(paths.lock, "a") as holder:
            if held:
                fcntl.flock(holder, fcntl.LOCK_EX)
            serving = script.ensure_poller(paths)
        assert serving == (held or code != script.SIGNED_OUT), (held, code, serving)
        assert len(spawned) == (not held and code not in (None, script.SIGNED_OUT)), (held, code, spawned)
print(states)`;
  const walked = spawnSync("python3", ["-c", walk, ciStatus], { env, encoding: "utf8", timeout: 60_000 });
  assert.equal(walked.status, 0, walked.stderr);
  assert.equal(walked.stdout.trim(), "12");
});

test("across successive reads, a reader has one poller at most and starts none after a refusal", (t) => {
  const { env } = fixture(t);
  const walk = `import fcntl, importlib.machinery, importlib.util, itertools, os, sys
loader = importlib.machinery.SourceFileLoader("ci_status", sys.argv[1])
script = importlib.util.module_from_spec(importlib.util.spec_from_loader("ci_status", loader))
loader.exec_module(script)
class Child:
    def __init__(self):
        self.code = None
    def poll(self):
        return self.code
children = []
def start(*args, **options):
    children.append(Child())
    return children[-1]
script.subprocess.Popen = start
paths = script.Paths("example/repo")
os.makedirs(paths.dir, exist_ok=True)
def read(held):
    with open(paths.lock, "a") as holder:
        if held:
            fcntl.flock(holder, fcntl.LOCK_EX)
        return script.ensure_poller(paths)
walks = 0
steps = list(itertools.product((False, True), ("stays", 0, 2, -9, script.SIGNED_OUT)))
for events in itertools.product(steps, repeat=4):
    walks += 1
    script.STARTED.clear()
    children.clear()
    assert read(False) and len(children) == 1
    for held, fate in events:
        child = children[-1]
        if child.code is None and fate != "stays":
            child.code = fate
        code, before = child.code, len(children)
        serving = read(held)
        assert serving == (held or code != script.SIGNED_OUT), (events, held, code)
        assert len(children) - before == (not held and code not in (None, script.SIGNED_OUT)), (events, held, code)
        assert sum(each.code is None for each in children) <= 1, events
        assert all(each.code != script.SIGNED_OUT for each in children[:-1]), events
print(walks)`;
  const walked = spawnSync("python3", ["-c", walk, ciStatus], { env, encoding: "utf8", timeout: 60_000 });
  assert.equal(walked.status, 0, walked.stderr);
  assert.equal(walked.stdout.trim(), String(10 ** 4));
});
