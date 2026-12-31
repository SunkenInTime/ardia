import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import test from "node:test";
import { cacheOf, ciStatus, fixture, until } from "./ci-status-fixtures.mjs";

const dispatched = (status, conclusion) => ({ id: 777, name: "macOS release dry run", path: ".github/workflows/release.yml", event: "workflow_dispatch", status, conclusion, display_title: "release" });

function wait(t, env, deadline = 40) {
  const reader = spawn(ciStatus, ["--run", "777", "--wait", "--deadline", String(deadline)], { env, stdio: ["ignore", "pipe", "pipe"] });
  const said = { text: "", code: null };
  for (const stream of [reader.stdout, reader.stderr]) stream.on("data", (chunk) => (said.text += chunk));
  const ended = new Promise((resolve) => reader.on("close", (code) => resolve((said.code = code))));
  t.after(() => reader.kill("SIGKILL"));
  return { said, ended };
}

const unreachable = { FAKE_GH_DOWN: "1", FAKE_GH_DOWN_MESSAGE: "HTTP 502: Server Error" };

async function failingPoller(t, env) {
  const poller = spawn(ciStatus, ["--serve"], { env: { ...env, ...unreachable }, stdio: "ignore" });
  t.after(() => poller.kill("SIGKILL"));
  const cached = join(cacheOf(env), "status.json");
  await until(() => existsSync(cached), 10_000, "the poller's first status");
  return () => JSON.parse(readFileSync(cached, "utf8")).poll;
}

function readerCalls(env) {
  const log = join(env.FAKE_DIR, "reader-calls.log");
  const count = () => (existsSync(log) ? readFileSync(log, "utf8").split("\n").filter(Boolean).length : 0);
  return { env: { ...env, GH_TOKEN: "valid", FAKE_GH_PARENT_LOG: log }, count };
}

for (const list of ["queued", "in_progress"]) test(`a dispatched run is followed to its end while GitHub's ${list} list keeps failing`, async (t) => {
  const { env, setRuns, calls } = fixture(t);
  setRuns(dispatched("in_progress", null));
  const { said, ended } = wait(t, { ...env, FAKE_GH_LISTS_DOWN: list });
  const polls = () => calls().filter((line) => line.includes(`status=${list}`)).length;
  await until(() => polls() >= 8 || said.code !== null, 30_000, "eight polls with a failing list");
  assert.equal(said.code, null, said.text);
  setRuns(dispatched("completed", "success"));
  assert.equal(await ended, 0, said.text);
});

test("a reader asks GitHub itself, once in a few polls, when the poller's calls keep failing", async (t) => {
  const { env, setRuns, calls } = fixture(t);
  setRuns(dispatched("in_progress", null));
  const polled = await failingPoller(t, env);
  const { said, ended } = wait(t, { ...env, GH_TOKEN: "valid" });
  const first = polled();
  await until(() => polled() >= first + 20 || said.code !== null, 30_000, "twenty more polls");
  assert.equal(said.code, null, said.text);
  setRuns(dispatched("completed", "failure"));
  assert.equal(await ended, 1, said.text);
  assert.match(said.text, /run 777 failure \.github\/workflows\/release\.yml/);
  const polls = polled() - first;
  const lookups = calls().filter((line) => line.endsWith("actions/runs/777 -i")).length - polls;
  assert.ok(lookups <= polls / 3 + 2, `${lookups} direct lookups in ${polls} polls`);
});

test("a wait that gives up says what the poller and GitHub answered", async (t) => {
  const { env } = fixture(t);
  const { said, ended } = wait(t, { ...env, ...unreachable });
  assert.equal(await ended, 2, said.text);
  assert.match(said.text, /never refreshed run 777; ask GitHub instead \(poller: .*HTTP 502.*; asked directly: .*HTTP 502/);
});

test("a reader whose own limit is spent asks once, and again only after the reset GitHub named", async (t) => {
  const spentFor = async (seconds) => {
    const { env } = fixture(t);
    const polled = await failingPoller(t, env);
    const reader = readerCalls(env);
    const reset = Math.floor(Date.now() / 1000) + seconds;
    const { said } = wait(t, { ...reader.env, FAKE_GH_SPENT_UNTIL: String(reset) });
    await until(() => reader.count() >= 1 || said.code !== null, 30_000, "the first direct lookup");
    return { polled, reader, reset, said };
  };
  const late = await spentFor(3600);
  const first = late.polled();
  await until(() => late.polled() >= first + 20, 30_000, "twenty more polls");
  assert.equal(late.said.code, null, late.said.text);
  assert.equal(late.reader.count(), 1, "the spent limit is left alone");
  const soon = await spentFor(2);
  await until(() => soon.reader.count() >= 2, 30_000, "a second direct lookup");
  assert.ok(Date.now() / 1000 >= soon.reset, "it asked again before the reset");
  assert.equal(soon.said.code, null, soon.said.text);
});

test("a direct lookup that uses up the deadline ends the wait with 124, on time", async (t) => {
  const { env } = fixture(t);
  await failingPoller(t, env);
  const reader = readerCalls(env);
  const { said, ended } = wait(t, { ...reader.env, FAKE_GH_SLOW: "10" }, 2);
  assert.equal(await ended, 124, said.text);
  assert.equal(reader.count(), 1, "the lookup had started");
  assert.match(said.text, /run 777 never showed up within 2s/);
});

test("a direct lookup gets only the time that is left", () => {
  const seconds = `import importlib.machinery, importlib.util, sys
loader = importlib.machinery.SourceFileLoader("ci_status", sys.argv[1])
script = importlib.util.module_from_spec(importlib.util.spec_from_loader("ci_status", loader))
loader.exec_module(script)
given = []
script.gh = lambda *args, timeout: given.append(timeout) or {"id": 777}
for left in (0.25, 5, 500):
    script.ask_for_run(script.Paths("example/repo"), 777, left)
print(given)`;
  const asked = spawnSync("python3", ["-c", seconds, ciStatus], { encoding: "utf8", timeout: 60_000 });
  assert.equal(asked.stdout.trim(), "[0.25, 5, 20]", asked.stderr);
});

test("every watched run gets its turn in time, whatever is watched after it", () => {
  const walk = `import importlib.machinery, importlib.util, itertools, sys
loader = importlib.machinery.SourceFileLoader("ci_status", sys.argv[1])
script = importlib.util.module_from_spec(importlib.util.spec_from_loader("ci_status", loader))
loader.exec_module(script)
walks = 0
for limit in (1, 2):
    for arrivals in itertools.product(range(3), repeat=6):
        for finishing in (False, True):
            walks += 1
            tried, waiting, following = {}, {}, 100
            for now, count in enumerate(arrivals, 1):
                for _ in range(count):
                    following -= 1
                    waiting[following] = [0, 0]
                for turn in waiting.values():
                    turn[0] += 1
                    turn[1] = max(turn[1], len(waiting))
                for key in script.longest_waiting(list(waiting), "run", tried, limit, now):
                    tried[f"run-{key}"] = now
                    waiting[key] = [0, 0]
                    if finishing:
                        del waiting[key]
                for key, (polls, most) in waiting.items():
                    assert polls < -(-most // limit) + 1, (limit, arrivals, finishing, key, polls, most)
print(walks)`;
  const walked = spawnSync("python3", ["-c", walk, ciStatus], { encoding: "utf8", timeout: 60_000 });
  assert.equal(walked.status, 0, walked.stderr);
  assert.equal(walked.stdout.trim(), String(2 * 3 ** 6 * 2));
});
