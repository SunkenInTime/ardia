import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { gitIn, writeLane } from "./ci-lane.mjs";
import "../lib/scratch-git.mjs";

const REPO = join(import.meta.dirname, "../..");
const STUCK = 180_000;
const RELEASES = ["release", "arch", "deploy", "ios-release"];
const TAKES_A_VALUE = /^(?:-[fFrR]|--(?:field|raw-field|ref|repo))$/;
const startedBy = (command) => {
  const words = (command.match(/(?:"[^"]*"|'[^']*'|\\[^\n]|[^\s"'\\])+/g) ?? []).map((word) => word.replace(/\\(.)|["']/g, "$1"));
  const workflow = words.find((word, at) => !word.startsWith("-") && !TAKES_A_VALUE.test(words[at - 1] ?? ""));
  return /^([\w./-]+)\.ya?ml[.,:]?$/.exec(workflow ?? "")?.[1];
};
const plainStarts = (text) => [...text.matchAll(/gh workflow run\b((?:\\\n|[^\n`;|&)])*)/g)].map(([, rest]) => startedBy(rest)).filter((name) => name && !RELEASES.includes(name)).map((name) => `${name}.yml`);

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
  const hold = (remote) => writeLane((args, input) => gitIn(work)(args.map((arg) => (arg === "origin" ? remote : arg)), input), { mode: "release", reason: `nightly of ${remote}`, until: new Date(Date.now() + 3_600_000).toISOString() });
  const waits = async (args, env = {}) => {
    const waiting = spawn(command, args, { cwd: tmpdir(), env: { ...environment, ...env }, detached: true, stdio: ["ignore", "ignore", "pipe"] });
    t.after(() => waiting.exitCode === null && waiting.signalCode === null && process.kill(-waiting.pid, "SIGKILL"));
    let said = "";
    for await (const chunk of waiting.stderr.setEncoding("utf8")) if (/\n/.test(said += chunk)) break;
    assert.equal(waiting.exitCode, null, said);
    return said;
  };
  return { root, work, start, hold, waits, seen: () => (existsSync(events) ? readFileSync(events, "utf8") : "") };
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
  assert.deepEqual(plainStarts("scripts/agent/start-workflow engine-ci.yml; gh workflow run release.yml -f a=b; plain `gh workflow run` skips it"), []);
});
