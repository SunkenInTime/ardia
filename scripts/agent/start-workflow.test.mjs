import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { pathToFileURL } from "node:url";
import { gitIn, writeLane } from "./ci-lane.mjs";
import "../lib/scratch-git.mjs";

const REPO = join(import.meta.dirname, "../..");
const STUCK = 180_000;
const RELEASES = ["release", "arch", "deploy", "ios-release"];
const TAKES_A_VALUE = /^(?:-[fFrR]|--(?:field|raw-field|ref|repo))$/;
const WORKFLOWS = join(REPO, ".github/workflows");
const FILE_TITLED = new Map(readdirSync(WORKFLOWS).flatMap((file) => {
  const title = /^name:\s*(["']?)(.+?)\1\s*$/m.exec(readFileSync(join(WORKFLOWS, file), "utf8"))?.[2];
  return title ? [[title.toLowerCase(), file.replace(/\.ya?ml$/, "")]] : [];
}));
const REST = /(?:\\[^]|(?<=[\s=])(?:"(?:\\[^]|[^"\\\n])*"|'[^'\n]*')|[^\n`;|&)])*/y;
const commandsIn = (text) => [...text.matchAll(/gh workflow run\b/g)].map(({ 0: { length }, index }) => {
  REST.lastIndex = index + length;
  return REST.exec(text)[0];
});
const READINGS = [/(?:"(?:\\[^]|[^"\\])*"|'[^']*'|\\[^\n]|[^\s"'\\])+/g, /(?:\\[^\n]|(?<=[\s=])(?:"(?:\\[^]|[^"\\])*"|'[^']*')|[^\s"'\\])+/g];
const startedBy = (command) => READINGS.map((reading) => {
  const words = (command.match(reading) ?? []).map((word) => word.replace(/\\(.)|["']/g, "$1"));
  const workflow = words.find((word, at) => !word.startsWith("-") && !TAKES_A_VALUE.test(words[at - 1] ?? ""));
  const named = (workflow ?? "").replace(/[.,:]$/, "");
  return /^([\w./-]+)\.ya?ml$/.exec(named)?.[1] ?? FILE_TITLED.get(named.toLowerCase()) ?? /^\d+$/.exec(named)?.[0];
}).find((name) => name && !RELEASES.includes(name));
const plainStarts = (text) => commandsIn(text).map(startedBy).filter(Boolean).map((name) => (/^\d+$/.test(name) ? name : `${name}.yml`));

const CLOCK = `
import { appendFileSync } from "node:fs";
import processes from "node:child_process";
import { syncBuiltinESMExports } from "node:module";
let clock = Number(process.env.CLOCK);
const sleeping = new Set();
process.on("message", (time) => {
  clock = time;
  for (const sleep of sleeping) if (clock >= sleep.until) {
    sleeping.delete(sleep);
    process.channel.unref();
    sleep.done();
  }
});
process.channel.unref();
Date.now = () => clock;
globalThis.setTimeout = (done, ms) => {
  sleeping.add({ until: clock + ms, done });
  process.channel.ref();
  process.send(ms);
};
const { spawnSync } = processes;
processes.spawnSync = (command, ...rest) => {
  if (command === "gh") appendFileSync(process.env.EVENTS, new Date(clock).toISOString() + " ");
  return spawnSync(command, ...rest);
};
syncBuiltinESMExports();
`;

function checkout(t) {
  const root = mkdtempSync(join(tmpdir(), "start-workflow-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const git = (...args) => execFileSync("git", args, { cwd: root });
  for (const name of ["ours", "theirs"]) git("init", "-q", "--bare", `${name}.git`);
  git("init", "-q", "work");
  const work = join(root, "work");
  for (const [name, value] of [["remote.origin.url", "https://github.com/Theirs/ardia.git"], [`url.${join(root, "ours.git")}.insteadOf`, "https://github.com/ours/ardia.git"], [`url.${join(root, "theirs.git")}.insteadOf`, "https://github.com/Theirs/ardia.git"], ["user.name", "t"], ["user.email", "t@localhost"]]) git("-C", work, "config", name, value);
  const agent = join(work, "scripts/agent");
  mkdirSync(agent, { recursive: true });
  for (const name of ["start-workflow", "ci-lane.mjs"]) copyFileSync(join(REPO, "scripts/agent", name), join(agent, name));
  const bin = join(root, "bin");
  mkdirSync(bin);
  writeFileSync(join(bin, "gh"), '#!/bin/bash\nprintf "gh" >> "$EVENTS"\nprintf " <%s>" "$@" >> "$EVENTS"\necho >> "$EVENTS"\necho "https://run"\n[ -z "$GH_SIGNAL" ] || kill -s "$GH_SIGNAL" $$\nexit "${GH_EXIT:-0}"\n');
  for (const path of [join(bin, "gh"), join(agent, "start-workflow")]) chmodSync(path, 0o755);
  const events = join(root, "events");
  const command = join(agent, "start-workflow");
  const environment = { ...process.env, ARDIA_CI_LANE: "", GH_REPO: "", PATH: `${bin}:${process.env.PATH}`, EVENTS: events };
  const start = (args, env = {}, cwd = work) => spawnSync(command, args, { cwd, encoding: "utf8", timeout: STUCK, env: { ...environment, ...env } });
  const hold = (remote, until = Date.now() + 3_600_000) => writeLane((args, input) => gitIn(work)(args.map((arg) => (arg === "origin" ? remote : arg)), input), { mode: "release", reason: `nightly of ${remote}`, until: new Date(until).toISOString() });
  const waits = async (args, env = {}) => {
    const waiting = spawn(command, args, { cwd: tmpdir(), env: { ...environment, ...env }, detached: true, stdio: ["ignore", "ignore", "pipe"] });
    t.after(() => waiting.exitCode === null && waiting.signalCode === null && process.kill(-waiting.pid, "SIGKILL"));
    let said = "";
    for await (const chunk of waiting.stderr.setEncoding("utf8")) if (/\n/.test(said += chunk)) break;
    assert.equal(waiting.exitCode, null, said);
    return said;
  };
  const onOurClock = (args, at) => {
    const shim = join(root, "clock.mjs");
    writeFileSync(shim, CLOCK);
    const running = spawn(command, args, { cwd: work, env: { ...environment, CLOCK: at, NODE_OPTIONS: `--import=${pathToFileURL(shim)}` }, detached: true, stdio: ["ignore", "ignore", "ignore", "ipc"] });
    const over = () => running.exitCode !== null || running.signalCode !== null;
    t.after(() => over() || process.kill(-running.pid, "SIGKILL"));
    const slept = [];
    let news = Promise.withResolvers();
    const tell = () => {
      news.resolve();
      news = Promise.withResolvers();
    };
    running.on("exit", tell).on("message", (ms) => {
      slept.push(ms);
      tell();
    });
    const asleep = async (count) => {
      while (slept.length < count && !over()) await news.promise;
      assert.ok(!over(), `it ended during the hold, after ${slept.length} waits`);
      return slept;
    };
    const ended = async () => {
      while (!over()) await news.promise;
      return running.exitCode;
    };
    return { setClock: (time) => running.send(time), asleep, ended };
  };
  return { root, work, start, hold, waits, onOurClock, seen: () => (existsSync(events) ? readFileSync(events, "utf8") : "") };
}

const OURS = "https://github.com/ours/ardia.git";
const ENGINE = ["engine-ci.yml", "--ref", "my branch", "-f", "a=b c"];
const STARTED = "gh <workflow> <run> <engine-ci.yml> <--ref> <my branch> <-f> <a=b c>";

test("a workflow starts in the checkout's own repository, with the arguments, the answer and the exit code of gh", (t) => {
  const { start, seen, root } = checkout(t);
  const done = start(ENGINE, { GH_EXIT: "7" }, root);
  assert.deepEqual([done.status, done.stdout, done.stderr], [7, "https://run\n", ""]);
  assert.equal(seen(), `${STARTED} <-R> <theirs/ardia>\n`);
});

test("a signal that ends gh ends the command the same way, not with an exit code", (t) => {
  const { start } = checkout(t);
  for (const signal of ["TERM", "INT"]) {
    const done = start(ENGINE, { GH_SIGNAL: signal });
    assert.deepEqual([done.status, done.signal], [null, `SIG${signal}`], done.stderr);
  }
});

test("a lane that can't be read doesn't stop a workflow", (t) => {
  const { start, seen, root } = checkout(t);
  rmSync(join(root, "theirs.git"), { recursive: true });
  const done = start(ENGINE);
  assert.equal(done.status, 0, done.stderr);
  assert.match(done.stderr, /couldn't read the switch, so nothing waits/);
  assert.equal(seen(), `${STARTED} <-R> <theirs/ardia>\n`);
});

test("a held lane keeps a workflow back, and lets a release's own builds through", async (t) => {
  const { start, seen, hold, waits } = checkout(t);
  hold("origin");
  assert.match(await waits(ENGINE), /^ci-lane: CI is held for a release until .* \(nightly of origin\); waiting/);
  assert.equal(seen(), "", "nothing starts during the hold");
  assert.equal(start(ENGINE, { ARDIA_CI_LANE: "release" }).status, 0);
  assert.equal(seen(), `${STARTED} <-R> <theirs/ardia>\n`, "a release doesn't wait for itself");
});

for (const [ending, early] of [["its time is up", 0], ["the release gives the machines back", 30_000]]) {
  test(`a workflow waits through the whole hold and starts by itself once ${ending}`, { timeout: STUCK }, async (t) => {
    const { hold, onOurClock, seen, work } = checkout(t);
    const from = Date.parse("2026-12-28T12:00:00Z");
    const until = from + 150_000;
    hold("origin", until);
    const { setClock, asleep, ended } = onOurClock(ENGINE, from);
    assert.deepEqual(await asleep(1), [60_000]);
    setClock(from + 60_000);
    assert.deepEqual(await asleep(2), [60_000, 60_000]);
    if (early) writeLane(gitIn(work), { mode: "normal" });
    else {
      setClock(from + 120_000);
      assert.deepEqual(await asleep(3), [60_000, 60_000, 30_000]);
    }
    assert.equal(seen(), "", "nothing starts during the hold");
    setClock(until - early);
    assert.equal(await ended(), 0);
    assert.equal(seen(), `${new Date(until - early).toISOString()} ${STARTED} <-R> <theirs/ardia>\n`, "it starts when the hold ends, not before");
  });
}

test("the hold is the one of the repository the workflow runs in, however it is named", async (t) => {
  const { start, seen, hold, waits } = checkout(t);
  hold(OURS);
  for (const named of [["-R", "ours/ardia"], ["--repo", "Ours/ardia"], ["--repo=ours/ardia"], ["-Rours/ardia"], ["-R", "github.com/ours/ardia"], ["-R", OURS]]) {
    assert.match(await waits([...named, ...ENGINE]), /nightly of https:.*ours/, named.join(" "));
  }
  assert.match(await waits(ENGINE, { GH_REPO: "ours/ardia" }), /nightly of https:.*ours/);
  assert.equal(seen(), "");
  assert.equal(start(ENGINE).status, 0, "another repository's hold keeps nothing back");
  assert.equal(start([...ENGINE, "-f", "-R=ours/ardia"]).status, 0, "a value that looks like a flag is a value");
  assert.equal(start([...ENGINE, "-R", "theirs/ardia"], { GH_REPO: "ours/ardia" }).status, 0, "-R wins, as in gh");
  assert.equal(seen().split("\n").length, 4);
  const before = seen();
  assert.equal(start([...ENGINE, "-R", "elsewhere.example/ours/ardia"]).status, 64);
  assert.equal(seen(), before, "a repository whose hold can't be checked starts nothing");
});

test("without a workflow it says how to use it and starts nothing", (t) => {
  const { start, seen } = checkout(t);
  assert.deepEqual([start([]).status, start(["--ref", "x.yml"]).status, start(["--help"]).status], [64, 64, 0]);
  assert.match(start(["--help"]).stdout, /^Start a GitHub workflow by hand[\s\S]*four hours at most/);
  assert.equal(seen(), "");
});

test("no guide or script starts a workflow past the release lane (#18780)", () => {
  const files = execFileSync("git", ["grep", "-lIE", "gh workflow run|/dispatches", "--", ".agents", ".github", "scripts", "**/README.md", ":!scripts/agent/start-workflow*"], { cwd: REPO, encoding: "utf8" }).trim().split("\n");
  const read = (path) => readFileSync(join(REPO, path), "utf8");
  assert.deepEqual(files.flatMap((path) => plainStarts(read(path)).map((name) => `${path}: ${name}`)), [], "say scripts/agent/start-workflow instead: it waits while a release holds the CI machines");
  const callers = files.filter((path) => !/\.test\.\w+$/.test(path) && /workflows\/[^\s"'`]+\/dispatches/.test(read(path)));
  assert.deepEqual(callers, ["scripts/agent/run", "scripts/release/nightly.mjs"], "only scripts/agent/run, which waits for the lane itself, and a release may call GitHub's dispatch address");
});

test("the rule tells a plain start from a waiting one and from a release's own", () => {
  assert.deepEqual(plainStarts("run gh workflow run engine-ci.yml --ref x, then `gh workflow run  linux.yml`"), ["engine-ci.yml", "linux.yml"]);
  for (const command of ["--ref topic linux.yml", "linux.yml;", "linux.yml && echo ok", '"linux.yml"', "linux.yaml", "-R {REPO} --ref BRANCH \\\n  linux.yml", "-f note=x linux.yml, then wait"]) {
    assert.deepEqual(plainStarts(`(gh workflow run ${command})`), ["linux.yml"], command);
  }
  assert.deepEqual(plainStarts("gh workflow run --ref main release.yml"), []);
  assert.deepEqual(plainStarts("gh workflow run --ref release.yml engine-ci.yml"), ["engine-ci.yml"], "a branch may be named like a workflow");
  assert.deepEqual(plainStarts("gh workflow run --ref engine-ci.yml release.yml"), []);
  assert.deepEqual(plainStarts("gh workflow run -f 'file=a b.yml' -R o/r engine-ci.yml"), ["engine-ci.yml"]);
  assert.deepEqual(plainStarts("gh workflow run -f note=hello\\ world engine-ci.yml"), ["engine-ci.yml"], "an escaped space stays in the value");
  assert.deepEqual(plainStarts("gh workflow run -f note=a\\ linux.yml release.yml"), []);
  for (const command of ["'Engine CI'", '"engine ci" --ref topic', "--ref topic Engine\\ CI", "-R o/r 'ENGINE CI', then wait"]) {
    assert.deepEqual(plainStarts(`gh workflow run ${command}`), ["engine-ci.yml"], command);
  }
  assert.deepEqual(plainStarts("gh workflow run 123456789 --ref x"), ["123456789"], "an ID doesn't say whose workflow it is");
  for (const own of ["Release", "'Arch repository'", "deploy", '"iOS Release"']) assert.deepEqual(plainStarts(`gh workflow run ${own}`), [], own);
  assert.deepEqual(plainStarts("what gh workflow run does with 'Engine CI' is another matter"), []);
  for (const value of ["'version=0.2;foo'", '"a|b & (c)"', "'say `x`'", '"a \\"b; c\\" d"', "a\\;b"]) {
    assert.deepEqual(plainStarts(`gh workflow run -f ${value} linux.yml; echo`), ["linux.yml"], value);
    assert.deepEqual(plainStarts(`gh workflow run -f ${value} release.yml; linux.yml`), [], value);
  }
  for (const quote of ["'", '"']) {
    assert.deepEqual(plainStarts(`run(${quote}gh workflow run linux.yml${quote}); then(${quote}release.yml${quote})`), ["linux.yml"], "the quote that ends the command opens nothing");
  }
  for (const quote of ["'", '"']) {
    const two = (first) => `execSync(${quote}${first}${quote}); execSync(${quote}gh workflow run linux.yml${quote})`;
    for (const first of ["gh workflow run release.yml ", "gh workflow run ", "cd a && gh workflow run release.yml -f a="]) assert.deepEqual(plainStarts(two(first)), ["linux.yml"], two(first));
  }
  assert.deepEqual(plainStarts(`execSync("gh workflow run -f 'a;b' linux.yml ")`), ["linux.yml"]);
  assert.deepEqual(plainStarts("it doesn't matter: gh workflow run -f 'a;b' linux.yml"), ["linux.yml"]);
  for (const [quote, inner] of [["'", '"'], ['"', "'"]]) {
    for (const after of [", { cwd: Qwork Q }", ", { env: { A: Qb;cQ } }", " + Q --ref xQ", ", [Qrelease.ymlQ]"].flatMap((text) => [text.replaceAll("Q", quote), text.replaceAll("Q", inner)])) {
      const call = (command) => `execSync(${quote}gh workflow run ${command}${quote}${after})`;
      for (const command of ["linux.yml", "linux.yml ", "--ref x linux.yml", "-f a=b linux.yml"]) assert.deepEqual(plainStarts(call(command)), ["linux.yml"], call(command));
      assert.deepEqual(plainStarts(call("release.yml")), [], call("release.yml"));
    }
  }
  assert.deepEqual(plainStarts('gh workflow run -f note=x"y z" linux.yml'), ["linux.yml"], "a quote inside a word");
  for (const before of ["For developers' builds, run `", "it's the users' turn: ", 'echo foo"bar"; ', "echo a'b'c'd; ", 'say "x: ', "5' "]) {
    for (const workflow of ["'Engine CI'", '"engine-ci.yml"', "-f 'a;b' engine-ci.yml", '--ref "a b" engine-ci.yml']) assert.deepEqual(plainStarts(`${before}gh workflow run ${workflow}`), ["engine-ci.yml"], before + workflow);
  }
  assert.deepEqual(plainStarts("don't type gh workflow run linux.yml; it's plain"), ["linux.yml"], "an apostrophe in a sentence isn't a quote");
  assert.deepEqual(plainStarts("scripts/agent/start-workflow engine-ci.yml; gh workflow run release.yml -f a=b; plain `gh workflow run` skips it"), []);
});
