import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { withKernelLock } from "../../lib/worktree-deps.mjs";
import { BusyTargetError, lastUsedMs, listFolders, measureBlocks, openPaths, pruneIncremental, pruneStaleObjects, staleObjects, supersededCaches, tidyTarget, usablePython, withIdleTarget } from "./build-folders-lib.mjs";

const cli = path.join(path.dirname(fileURLToPath(import.meta.url)), "build-folders");
const root = fs.realpathSync(fs.mkdtempSync(path.join(tmpdir(), "build-folders-")));
test.after(() => fs.rmSync(root, { recursive: true, force: true }));
const onMac = process.platform === "darwin";
const HOUR = 3_600_000;
let serial = 0;
const fresh = () => path.join(root, `home-${serial++}`);
const write = (file, text = "x") => {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text);
};

function folder(home, name) {
  const dir = path.join(home, name);
  write(path.join(dir, "CACHEDIR.TAG"));
  write(path.join(dir, "debug", "build", "ui", "out"), "y".repeat(64 * 1024));
  return dir;
}

test("lsof sees this process's open files", { skip: spawnSync("lsof", ["-v"]).error && "needs lsof" }, () => {
  const file = path.join(fresh(), "held");
  write(file);
  const fd = fs.openSync(file, "r");
  assert.ok(openPaths().includes(file));
  fs.closeSync(fd);
});

const unit = "ui-0123456789abcdef";
const object = (generation, part = "a") => `${unit}.${part}.${generation}.rcgu.o`;

test("pruning keeps the objects the artifact names, whatever their age, and everything when no artifact says", () => {
  const out = path.join(fresh(), "debug", "build", "ui", "h", "out");
  for (const generation of ["g1", "g2", "g3"]) for (const part of ["a", "b"]) write(path.join(out, object(generation, part)));
  fs.utimesSync(path.join(out, object("g2")), 1, 1);
  assert.deepEqual(staleObjects(out), [], "nothing says which set is current");
  write(path.join(out, unit), Buffer.concat([Buffer.alloc(8 * 1024 * 1024 - 20), Buffer.from(`/t/${object("g2")}\0/t/${object("g2", "b")}\0`)]));
  write(path.join(out, "other-0123456789abcdef.a.g1.rcgu.o"));
  assert.equal(pruneStaleObjects(out, { measure: () => null }).files, 4);
  assert.deepEqual(fs.readdirSync(out).sort(), ["other-0123456789abcdef.a.g1.rcgu.o", unit, object("g2"), object("g2", "b")].sort());
});

function incrementalTarget() {
  const target = folder(fresh(), "ardia/target/agent-run-cargo-build-1");
  const unitIn = (...parts) => {
    const dir = path.join(target, ...parts);
    write(path.join(dir, "s-1", "dep-graph.bin"));
    return dir;
  };
  for (const profile of ["debug", "aarch64-apple-darwin/debug"]) write(path.join(target, profile, ".cargo-lock"), "");
  return { target, unitIn, used: (dir) => fs.utimesSync(path.join(dir, "s-1"), new Date(Date.now() + 5 * HOUR), new Date(Date.now() + 5 * HOUR)) };
}

test("incremental caches nothing used for 6 h go, for every profile, and nothing else does", () => {
  const { target, unitIn, used } = incrementalTarget();
  const idle = [unitIn("debug", "incremental", "ui-1abc"), unitIn("aarch64-apple-darwin", "debug", "incremental", "ui-1abc")];
  const kept = [unitIn("debug", "incremental", "state-2def"), unitIn("debug", "build", "incremental", "0123456789abcdef"), unitIn("notes", "incremental", "mine")];
  used(kept[0]);
  fs.symlinkSync(kept[2], path.join(target, "debug", "incremental", "link"));
  for (const dir of idle) for (const part of ["s-1/dep-graph.bin", "s-1", "."]) fs.utimesSync(path.join(dir, part), 1, 1);
  assert.equal(pruneIncremental(target, { measure: () => null }).folders, 0, "a clone of an old snapshot counts from when it was made, whatever its times say");
  assert.deepEqual(pruneIncremental(target, { now: Date.now() + 7 * HOUR, measure: () => null }), { folders: 2, unique: null });
  assert.deepEqual([...idle, ...kept].map((dir) => fs.existsSync(path.join(dir, "s-1", "dep-graph.bin"))), [false, false, true, true, true]);
});

test("the daily tidy deletes only what newer builds replaced, and nothing of a target nested in this one", () => {
  const { target, unitIn } = incrementalTarget();
  const versions = (...profile) => Array.from({ length: 8 }, (_, age) => unitIn(...profile, "incremental", `ui-${age}`));
  const own = versions("debug");
  const others = [...versions("other", "debug"), unitIn("debug", "incremental", "state-2def")];
  for (const name of ["other/.rustc_info.json", "other/debug/.cargo-lock", "debug/tool/CACHEDIR.TAG"]) write(path.join(target, name), "");
  const replaced = [stale(target), stale(path.join(target, "debug", "tool"))];
  const usedAt = (hoursOf) => (dir) => ({ mtimeMs: hoursOf(Number(/ui-(\d)/.exec(dir)?.[1] ?? 0)) * HOUR, ctimeMs: 0, birthtimeMs: 0, isDirectory: () => true });
  const superseded = (statOf) => supersededCaches(path.join(target, "debug"), { statOf });
  assert.deepEqual(superseded(usedAt((age) => 100 - age / 2)), [], "eight variants in use on one day all stay");
  assert.deepEqual(superseded((dir) => usedAt(() => (dir.includes("ui-") ? 1 : 100))(dir)), [], "caches used at the same moment didn't replace each other");
  assert.deepEqual(tidyTarget(target, { statOf: usedAt((age) => 100 - age * 4) }), { objects: 1, caches: 2 }, "age counts from the newest cache, not from now");
  assert.deepEqual(replaced.map((file) => fs.existsSync(file)), [false, true], "a target inside a profile keeps its own objects");
  assert.deepEqual([...own, ...others].filter((dir) => !fs.existsSync(dir)), own.slice(6));
});

test("--prune drops old incremental caches and says so, and leaves them while cargo holds the folder", { skip: !onMac && "needs lsof and lockf" }, () => {
  const { target, unitIn } = incrementalTarget();
  const unit = unitIn("debug", "incremental", "ui-1abc");
  const sevenHoursOn = "data:text/javascript,const now = Date.now; Date.now = () => now() + 25200000;";
  const prune = () => spawnSync(process.execPath, ["--import", sevenHoursOn, cli, "--prune", target], { encoding: "utf8" });
  assert.equal(withKernelLock(path.join(target, "debug", ".cargo-lock"), prune).status, 75);
  assert.equal(fs.existsSync(unit), true);
  const pruned = prune();
  assert.equal(pruned.status, 0, pruned.stderr);
  assert.match(pruned.stderr, /removed 1 folder\(s\) of incremental cache unused for 6 h from /);
  assert.equal(fs.existsSync(unit), false);
});

test("unique blocks leave out what a clone or a hard link elsewhere still holds", { skip: (!onMac && "APFS clones need macOS") || (!usablePython() && "needs python3") }, () => {
  const home = fresh();
  const size = 1024 * 1024;
  const one = path.join(home, "one");
  write(path.join(one, "lib"), "z".repeat(size));
  spawnSync("cp", ["-cR", one, path.join(home, "two")]);
  write(path.join(one, "own"), "q".repeat(size));
  fs.linkSync(path.join(one, "own"), path.join(home, "outside"));
  const measured = measureBlocks([one, path.join(home, "two")]);
  assert.ok(measured, "unique-blocks.py measured nothing");
  assert.deepEqual(measured.roots.map((entry) => entry.unique), [0, 0]);
  assert.equal(measured.roots[0].allocated, 2 * size);
  assert.equal(measured.together.unique, size, "both clones together free the shared megabyte once");
});

function withPython(script, run) {
  const bin = path.join(fresh(), "bin");
  write(path.join(bin, "python3"), `#!/bin/sh\n${script}\n`);
  fs.chmodSync(path.join(bin, "python3"), 0o755);
  const { PATH } = process.env;
  process.env.PATH = `${bin}:${PATH}`;
  try {
    return run();
  } finally {
    process.env.PATH = PATH;
  }
}

test("a size helper that never ends is stopped, and the prune goes on without the size", { skip: !onMac && "the helper only runs on macOS", timeout: 60_000 }, () => {
  const started = Date.now();
  assert.equal(withPython("exec sleep 50", () => measureBlocks([], { filesFrom: ["/a"], timeoutMs: 300 })), null);
  assert.ok(Date.now() - started < 30_000, "it waited for the helper");
});

test("the size helper reads its list from a file, so neither side can wait for the other", { skip: !onMac && "the helper only runs on macOS" }, () => {
  const names = ["/a b", "/c"];
  const seen = withPython(`[ -f /dev/stdin ] || exit 1\nprintf '{"list":"%s"}' "$(tr '\\0' '|')"`, () => measureBlocks([], { filesFrom: names }));
  assert.deepEqual(seen, { list: names.join("|") });
});

test("a full temporary volume costs the prune its size report, not the prune", { skip: !onMac && "the helper only runs on macOS" }, () => {
  const out = path.join(fresh(), "debug", "build", "ui", "h", "out");
  for (const generation of ["g1", "g2"]) write(path.join(out, object(generation)));
  write(path.join(out, unit), `/t/${object("g2")}\0`);
  const { TMPDIR } = process.env;
  process.env.TMPDIR = path.join(root, "no-such-folder");
  try {
    assert.equal(pruneStaleObjects(out).files, 1);
  } finally {
    if (TMPDIR === undefined) delete process.env.TMPDIR;
    else process.env.TMPDIR = TMPDIR;
  }
  assert.deepEqual(fs.readdirSync(out).sort(), [unit, object("g2")].sort());
});

test("the listing names each folder and deletes nothing", () => {
  const home = fresh();
  const dir = folder(home, "ardia-remote/target/wt");
  const shown = spawnSync(process.execPath, [cli], { env: { ...process.env, HOME: home }, encoding: "utf8" });
  assert.equal(shown.status, 0, shown.stderr);
  assert.match(shown.stdout, /ardia-remote\/target\/wt \(used in the last 6 h\)\n0 idle folder/);
  assert.equal(listFolders({ home }).length, 1);
  assert.equal(fs.existsSync(dir), true);
});

test("the listing knows agent build folders by name and content, and says which are in use", () => {
  const home = fresh();
  const dir = folder(home, "ardia-remote/target/wt");
  for (const other of ["ardia/target/warm-main", "ardia/target/debug", "elsewhere"]) folder(home, other);
  write(path.join(home, "ardia-remote", "target", "notes", "plan.md"));
  fs.symlinkSync(path.join(home, "elsewhere"), path.join(home, "ardia-remote", "target", "link"));
  const list = (hours, open) => listFolders({ home, now: Date.now() + hours * HOUR, open }).map((entry) => [entry.path, entry.busy]);
  assert.deepEqual(list(7, []), [[dir, null]]);
  assert.match(list(5, [])[0][1], /used in the last 6 h/);
  assert.match(list(7, [path.join(dir, "debug", "ui-test")])[0][1], /holds it open/);
  assert.match(list(7, null)[0][1], /can't tell/);
});

test("a write to a crate's incremental folder counts as use", () => {
  const dir = folder(fresh(), "ardia-remote/target/wt");
  const session = path.join(dir, "debug", "incremental", "ui-1");
  write(path.join(session, "s-1", "dep"));
  const usedAt = (field) => lastUsedMs(dir, { statOf: (file) => ({ mtimeMs: 1, ctimeMs: 1, birthtimeMs: 1, isDirectory: () => fs.statSync(file).isDirectory(), ...(file === session && { [field]: 9 }) }) });
  assert.equal(usedAt("none"), 1);
  for (const field of ["mtimeMs", "ctimeMs", "birthtimeMs"]) assert.equal(usedAt(field), 9);
});

function stale(dir) {
  const out = path.join(dir, "debug", "build", "ui", "h", "out");
  write(path.join(out, object("old")));
  write(path.join(out, object("new")));
  write(path.join(out, unit), `/t/${object("new")}\0`);
  return path.join(out, object("old"));
}
const prune = (dir, how = "--prune") => spawnSync(process.execPath, [cli, how, dir], { encoding: "utf8" });

test("--prune deletes nothing while cargo holds the folder's lock, and holds that lock itself while it deletes", { skip: !onMac && "needs lsof and flock" }, () => {
  const dir = folder(fresh(), "ardia-remote/target/wt");
  const old = stale(dir);
  const lock = path.join(dir, "debug", ".cargo-lock");
  write(lock, "");
  const taken = () => spawnSync("perl", ["-e", 'use Fcntl ":flock"; open(my $f, "<", $ARGV[0]) or exit 2; exit(flock($f, LOCK_EX | LOCK_NB) ? 0 : 1)', lock]).status === 1;
  for (const how of ["--prune", "--tidy"]) withKernelLock(lock, () => assert.equal(prune(dir, how).status, 75));
  assert.equal(fs.existsSync(old), true);
  assert.equal(withIdleTarget(dir, taken), true, "the lock is held while the action runs, and its own holder doesn't count as use");
  assert.throws(() => withIdleTarget(dir, () => assert.fail("ran"), { open: () => [path.join(dir, "debug", "ui-test")] }), BusyTargetError);
  assert.equal(prune(dir).status, 0);
  assert.equal(fs.existsSync(old), false);
});

test("a cargo lock that can't be opened counts as in use; an error from the action itself comes through", { skip: (!onMac || process.getuid() === 0) && "needs lsof and a user who can be refused" }, () => {
  const dir = folder(fresh(), "ardia-remote/target/wt");
  const old = stale(dir);
  assert.throws(() => withIdleTarget(dir, () => { throw new TypeError("mine"); }), TypeError);
  const lock = path.join(dir, "debug", ".cargo-lock");
  write(lock, "");
  fs.chmodSync(lock, 0o400);
  const refused = prune(dir);
  assert.equal(refused.status, 75, refused.stderr);
  assert.match(refused.stderr, /cargo lock can't be taken/);
  assert.equal(fs.existsSync(old), true);
});

test("--prune refuses a folder that isn't a cargo target, and skips a missing or empty one", () => {
  const home = fresh();
  const old = stale(path.join(home, "mine"));
  assert.equal(prune(path.join(home, "mine")).status, 64);
  assert.equal(fs.existsSync(old), true);
  fs.mkdirSync(path.join(home, "empty"));
  for (const name of ["empty", "missing"]) assert.equal(prune(path.join(home, name)).status, 0);
});

test("locked cargo's tidy runs once a day, an hour after a busy folder, and never where it doesn't belong", { skip: !onMac && "needs macOS, with its lsof and touch" }, () => {
  const home = fresh();
  const seedHelper = path.join(path.dirname(cli), "..", "..", "lib", "warm-seed.sh");
  const tidy = (dir, extra = {}) => {
    const env = { ...process.env, HOME: home, CARGO_TARGET_DIR: dir, ARDIA_WARM_ROOT: path.join(home, "warm"), ...extra };
    for (const name of ["CI", "ARDIA_TIDY_TARGET"]) if (!(name in extra)) delete env[name];
    const result = spawnSync("bash", ["-c", '. "$1" && ardia_tidy_target', "bash", seedHelper], { env, encoding: "utf8" });
    assert.equal(result.status, 0, result.stderr);
    return result.stderr;
  };
  const stampOf = (dir) => path.join(dir, ".ardia-tidied");
  const ageMinutes = (dir) => (Date.now() - fs.lstatSync(stampOf(dir)).mtimeMs) / 60_000;
  const dir = folder(home, "worktree/target");
  const lock = path.join(dir, "debug", ".cargo-lock");
  write(lock, "");
  const old = stale(dir);
  for (const off of [{ ARDIA_TIDY_TARGET: "0" }, { CI: "1" }]) assert.equal(tidy(dir, off), "");
  assert.equal(fs.existsSync(stampOf(dir)), false);
  withKernelLock(lock, () => assert.equal(tidy(dir), ""));
  assert.equal(fs.existsSync(old), true);
  assert.ok(ageMinutes(dir) > 1378 && ageMinutes(dir) < 1382, "the next try is an hour away");
  fs.utimesSync(stampOf(dir), 1, 1);
  assert.match(tidy(dir), /removed 1 debug objects and 0 incremental caches/);
  assert.equal(fs.existsSync(old), false);
  stale(dir);
  assert.equal(tidy(dir), "", "once a day");
  assert.equal(fs.existsSync(old), true);
  const kept = path.join(home, "kept.txt");
  write(kept, "mine");
  fs.rmSync(stampOf(dir));
  fs.symlinkSync(kept, stampOf(dir));
  fs.lutimesSync(stampOf(dir), 1, 1);
  assert.match(tidy(dir), /removed 1 debug objects/);
  assert.equal(fs.readFileSync(kept, "utf8"), "mine", "a linked stamp is replaced, never written through");
  for (const name of ["ardia/target/agent-run-cargo-build-1", "warm/test"]) {
    const skipped = folder(home, name);
    const object = stale(skipped);
    write(path.join(skipped, "debug", ".cargo-lock"), "");
    assert.equal(tidy(skipped), "");
    assert.deepEqual([fs.existsSync(object), fs.existsSync(stampOf(skipped))], [true, false], name);
  }
});
