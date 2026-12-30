import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, relative } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { checkedScratchFolder, endCiStatusWatchers, scratchFolder, watchersIn } from "./ci-status-watchers.mjs";
import { groupAlive } from "./pid.mjs";

const repo = fileURLToPath(new URL("../..", import.meta.url));
const skip = process.platform === "win32" && "ci-status needs a Unix file lock";

async function until(ready, what) {
  for (const deadline = Date.now() + 20_000; !ready(); ) {
    assert.ok(Date.now() < deadline, `timed out waiting for ${what}`);
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
}

test("it refuses anything but a folder scratchFolder made in the temp folder", async (t) => {
  const own = scratchFolder("ci-status-watchers-");
  const foreign = realpathSync(mkdtempSync(join(tmpdir(), "ci-status-watchers-")));
  t.after(() => [own, foreign].forEach((folder) => rmSync(folder, { recursive: true, force: true })));
  const temp = realpathSync(tmpdir());
  const inner = join(own, "inner");
  const link = join(own, "link-abc123");
  const file = join(own, "file-abc123");
  mkdirSync(inner);
  symlinkSync(foreign, link);
  writeFileSync(file, "");
  assert.equal(checkedScratchFolder(own), own);
  for (const [folder, why] of [
    ["", /not an absolute path/],
    [undefined, /not an absolute path/],
    [null, /not an absolute path/],
    [[own], /not an absolute path/],
    [relative(process.cwd(), own), /not an absolute path/],
    ["/", /not inside the temp folder/],
    [temp, /not inside the temp folder/],
    [dirname(temp), /not inside the temp folder/],
    [`${own}/`, /not an existing folder under its real path/],
    [`${own}/..`, /not an existing folder under its real path/],
    [`${own.slice(0, -1)}`, /not an existing folder/],
    [link, /not an existing folder/],
    [file, /not an existing folder/],
    [inner, /no random ending/],
    [foreign, /not made by scratchFolder/],
  ]) {
    assert.throws(() => checkedScratchFolder(folder), why, String(folder));
    await assert.rejects(endCiStatusWatchers(folder), why, String(folder));
  }
});

test("it picks this folder's ci-status watcher and readers and nothing else", () => {
  const folder = "/tmp/x-abc123";
  const row = (pid, args, rest = {}) => ({ pid, ppid: 1, pgid: pid, uid: 501, started: "Tue Dec 22 23:12:04 2026", args, ...rest });
  const watcher = `/usr/bin/python3 ${folder}/repo/scripts/dev/agent/ci-status --serve`;
  const picked = (rows, before = []) => watchersIn(folder, rows, new Set(before), 900, 501).map(({ pid }) => pid);
  assert.deepEqual(picked([row(10, watcher), row(11, `python3 ${folder}/ci-status --serve`), row(12, `/Library/Python.app/Contents/MacOS/Python ${folder}/ci-status --serve`), row(13, `/usr/bin/python3 ${folder}/ci-status --run 5 --wait`)]), [10, 11, 12, 13]);
  for (const args of [
    `bash -c ps; ${watcher}`,
    `/bin/zsh -c tail -f ${folder}/gh.log`,
    `grep ${folder}/ci-status --serve`,
    `/usr/bin/python3 ${folder}4/ci-status --serve`,
    `/usr/bin/python3 /elsewhere${folder}/ci-status --serve`,
    `/usr/bin/python3 ${folder}/not-ci-status --serve`,
    `/usr/bin/python3 /home/me/ardia/scripts/dev/agent/ci-status --serve`,
    `${watcher} # looked up by an agent`,
    "/Applications/Ardia.app/Contents/MacOS/Ardia",
  ]) assert.deepEqual(picked([row(10, args)]), [], args);
  assert.deepEqual(picked([row(10, watcher)], ["10 Tue Dec 22 23:12:04 2026"]), [], "it ran before the folder was made");
  assert.deepEqual(picked([row(10, watcher)], ["10 Mon Dec 21 08:00:00 2026"]), [10], "an older process had the same number");
  assert.deepEqual(picked([row(10, watcher, { uid: 0 })]), [], "another user's");
  assert.deepEqual(picked([row(900, watcher, { ppid: 800 }), row(800, watcher, { ppid: 700 }), row(700, watcher)]), [], "itself and its parents");
});

async function runningWatcher(t) {
  const folder = scratchFolder("ci-status-watchers-");
  const bin = join(folder, "bin");
  mkdirSync(bin);
  copyFileSync(join(repo, "scripts/dev/agent", "ci-status"), join(folder, "ci-status"));
  writeFileSync(join(bin, "gh"), `#!/bin/bash\nfor ((n = 0; ; n++)); do mkdir -p "${folder}"; : > "${folder}/late.$n"; sleep 0.002; done\n`);
  chmodSync(join(bin, "gh"), 0o755);
  const env = { ...process.env, PATH: `${bin}:${process.env.PATH}`, AC_CI_CACHE: join(folder, "cache"), AC_CI_REPO: "example/repo", AC_CI_POLL: "0.05", AC_CI_IDLE_EXIT: "20" };
  const watcher = spawn("python3", [join(folder, "ci-status"), "--serve"], { detached: true, stdio: "ignore", env });
  const ended = once(watcher, "exit");
  t.after(async () => {
    if (watcher.exitCode === null && watcher.signalCode === null) process.kill(-watcher.pid, "SIGKILL");
    await ended;
    rmSync(folder, { recursive: true, force: true });
  });
  const wroteLate = () => existsSync(folder) && readdirSync(folder).some((name) => name.startsWith("late."));
  await until(wroteLate, "the watcher's gh to write");
  return { folder, env, ended, wroteLate, pid: watcher.pid };
}

test("a watcher left running brings the folder back after the delete", { skip }, async (t) => {
  const { folder, wroteLate } = await runningWatcher(t);
  try {
    rmSync(folder, { recursive: true, force: true });
  } catch (error) {
    assert.equal(error.code, "ENOTEMPTY");
  }
  await until(wroteLate, "the folder to come back");
});

test("once the watcher, its gh and a reader have ended the folder stays deleted, and a shell naming it lives on", { skip }, async (t) => {
  let reader;
  t.after(() => reader?.kill("SIGKILL"));
  const { folder, env, ended } = await runningWatcher(t);
  reader = spawn("python3", [join(folder, "ci-status"), "--run", "5", "--wait", "--deadline", "15"], { stdio: "ignore", env });
  const readerEnded = once(reader, "exit");
  const cache = join(folder, "cache");
  await until(() => readdirSync(cache).some((name) => existsSync(join(cache, name, "watch", "run-5"))), "the reader to be waiting");
  const bystanders = [`: ${folder}/ci-status --serve; read -r _`, `: python3 ${folder}/ci-status --serve; read -r _`].map((command) => spawn("bash", ["-c", command], { detached: true, stdio: ["pipe", "ignore", "ignore"] }));
  t.after(() => bystanders.forEach((bystander) => bystander.kill("SIGKILL")));
  await Promise.all(bystanders.map((bystander) => once(bystander, "spawn")));
  await endCiStatusWatchers(folder);
  rmSync(folder, { recursive: true, force: true });
  assert.deepEqual(await ended, [null, "SIGKILL"]);
  assert.deepEqual(await readerEnded, [null, "SIGKILL"]);
  assert.ok(!existsSync(folder));
  for (const bystander of bystanders) assert.deepEqual([bystander.exitCode, bystander.signalCode], [null, null]);
});

test("a watcher that won't end is named instead of waited for", { skip }, async (t) => {
  const { folder, pid } = await runningWatcher(t);
  const ignored = t.mock.method(process, "kill", () => true);
  const ending = endCiStatusWatchers(folder, -1).finally(() => ignored.mock.restore());
  await assert.rejects(ending, /ci-status watchers still run in .*\n.*ci-status --serve/);
  assert.deepEqual(ignored.mock.calls.map((call) => call.arguments), [[-pid, "SIGKILL"]]);
});

test("a first look that outlasts the patience still ends the watcher", { skip }, async (t) => {
  const { folder, ended, pid } = await runningWatcher(t);
  const times = [0];
  const now = () => times.shift() ?? 301;
  const wait = () => until(() => !groupAlive(pid), "the watcher's group to end");
  await endCiStatusWatchers(folder, 300, { now, wait });
  assert.deepEqual(await ended, [null, "SIGKILL"]);
});

test("a watcher that dies between the look and the signal is ended, not reported", { skip }, async (t) => {
  const { folder, ended } = await runningWatcher(t);
  const kill = process.kill.bind(process);
  const signalled = [];
  const reported = t.mock.method(process, "kill", (target, signal) => {
    signalled.push(target);
    kill(target, signal);
    const left = () => execFileSync("ps", ["-A", "-o", "pid=,pgid=,stat="], { encoding: "utf8" }).split("\n").map((line) => line.trim().split(/\s+/)).filter(([, pgid]) => Number(pgid) === -target);
    for (const deadline = Date.now() + 20_000; left().some(([, , stat]) => !stat.startsWith("Z")); ) assert.ok(Date.now() < deadline, "the group still runs");
    assert.ok(left().some(([pid]) => Number(pid) === -target), "the dead watcher waits for this process to collect it");
    if (process.platform === "darwin") assert.throws(() => kill(target, signal), { code: "EPERM" });
    throw Object.assign(new Error("kill EPERM"), { code: "EPERM" });
  });
  await endCiStatusWatchers(folder).finally(() => reported.mock.restore());
  assert.equal(signalled.length, 1);
  assert.ok(signalled[0] < 0);
  assert.deepEqual(await ended, [null, "SIGKILL"]);
});

test("a watcher this process may not signal is named", { skip }, async (t) => {
  const { folder, pid } = await runningWatcher(t);
  const refused = t.mock.method(process, "kill", () => {
    throw Object.assign(new Error("kill EPERM"), { code: "EPERM" });
  });
  let clock = 0;
  const wait = async (ms) => {
    clock += ms;
  };
  const ending = endCiStatusWatchers(folder, 30, { now: () => clock, wait }).finally(() => refused.mock.restore());
  await assert.rejects(ending, /ci-status watchers still run in .*\n.*ci-status --serve/);
  assert.deepEqual(refused.mock.calls.map((call) => call.arguments), [[-pid, "SIGKILL"], [-pid, "SIGKILL"]]);
});

test("the script tests that run ci-status end its watchers and delete once", () => {
  const files = execFileSync("git", ["-C", repo, "ls-files", "-z", "scripts/*.test.mjs", "scripts/*-fixtures.mjs"], { encoding: "utf8", maxBuffer: 1 << 26 }).split("\0").filter((file) => file && existsSync(join(repo, file)) && file !== "scripts/lib/ci-status-watchers.test.mjs");
  const text = (file) => readFileSync(join(repo, file), "utf8");
  const running = files.filter((file) => /["']ci-status["']/.test(text(file)));
  assert.deepEqual(running, ["scripts/dev/agent/ci-status-fixtures.mjs", "scripts/dev/agent/run.test.mjs"]);
  assert.deepEqual(running.filter((file) => !/await endCiStatusWatchers\(scratch\);\n\s*rmSync\(scratch, \{ recursive: true, force: true \}\);/.test(text(file)) || /\bmaxRetries\b/.test(text(file))), []);
});
