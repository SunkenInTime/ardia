import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { withIdleTarget } from "./build-folders-lib.mjs";
import { mayPruneVersions, oldVersions, ownCrates, pruneOldVersions, slotOf } from "./old-versions.mjs";

const cli = path.join(path.dirname(fileURLToPath(import.meta.url)), "build-folders");
const root = fs.realpathSync(fs.mkdtempSync(path.join(tmpdir(), "old-versions-")));
test.after(() => fs.rmSync(root, { recursive: true, force: true }));
const HOUR = 3_600_000;
const own = new Set(["ardia-ui", "gpui"]);
let serial = 0;

function slotFolder({ slot = "cargo-build-1", optIn = true } = {}) {
  const home = path.join(root, `home-${serial++}`);
  const target = path.join(home, "ardia/target", `agent-run-${slot}`);
  fs.mkdirSync(path.join(target, "debug/build"), { recursive: true });
  fs.writeFileSync(path.join(target, "CACHEDIR.TAG"), "");
  fs.writeFileSync(path.join(target, "debug/.cargo-lock"), "");
  fs.mkdirSync(path.join(home, ".config/ardia"), { recursive: true });
  if (optIn) fs.writeFileSync(path.join(home, ".config/ardia/prune-old-versions"), "");
  return { home, target, env: { ...process.env, HOME: home, AC_LOCKED_CARGO_SLOT: slot } };
}

function version(target, crate, hash, { hours, kind = `lib-${crate.replace("-", "_")}`, profile = "debug" }) {
  const dir = path.join(target, profile, "build", crate, hash.padStart(16, "0"));
  fs.mkdirSync(path.join(dir, "fingerprint"), { recursive: true });
  fs.mkdirSync(path.join(dir, "out"));
  fs.writeFileSync(path.join(dir, "out/lib.rlib"), "x".repeat(8192));
  for (const name of [kind, `${kind}.json`, `dep-${kind}`, "invoked.timestamp"]) {
    fs.writeFileSync(path.join(dir, "fingerprint", name), "x");
    const at = new Date(Date.now() - hours * HOUR);
    fs.utimesSync(path.join(dir, "fingerprint", name), at, at);
  }
  return dir;
}

const left = (target) => fs.globSync(["*/build/*/*", "*/*/build/*/*"], { cwd: target }).map((file) => path.basename(file).replace(/^0+/, "")).sort();

test("only older versions of this repository's crates go, and the newest of each crate, kind and profile stays", () => {
  const { home, target, env } = slotFolder();
  version(target, "ardia-ui", "a1", { hours: 9 });
  version(target, "ardia-ui", "a2", { hours: 5 });
  version(target, "ardia-ui", "a3", { hours: 4 });
  version(target, "ardia-ui", "a4", { hours: 90, kind: "test-lib-ardia_ui" });
  version(target, "ardia-ui", "a5", { hours: 90, profile: "release" });
  version(target, "gpui", "b1", { hours: 1.5 });
  version(target, "gpui", "b2", { hours: 1 });
  version(target, "serde", "c1", { hours: 90 });
  version(target, "serde", "c2", { hours: 80 });
  fs.mkdirSync(path.join(target, "debug/build/ardia-ui/notes"));
  fs.mkdirSync(path.join(target, "debug/build/ardia-ui/00000000000000d1/out"), { recursive: true });
  assert.equal(pruneOldVersions(target, { own, home, env }).versions, 2);
  assert.deepEqual(left(target), ["a3", "a4", "a5", "b1", "b2", "c1", "c2", "d1", "notes"]);
});

test("a build with an explicit target is cleaned the same way, apart from the host's own profiles", () => {
  const { home, target, env } = slotFolder();
  const outside = path.join(root, `outside-${serial++}`);
  version(target, "ardia-ui", "a1", { hours: 90 });
  for (const [hash, hours] of [["b1", 9], ["b2", 5], ["b3", 1]]) version(target, "ardia-ui", hash, { hours, profile: "aarch64-apple-darwin/release" });
  version(target, "ardia-ui", "c1", { hours: 90, profile: "x86_64-apple-darwin/release" });
  for (const [hash, hours] of [["d1", 9], ["d2", 5]]) version(target, "ardia-ui", hash, { hours, profile: "my-old-note/debug" });
  for (const [hash, hours] of [["e1", 9], ["e2", 5]]) version(outside, "ardia-ui", hash, { hours, profile: "release" });
  fs.symlinkSync(outside, path.join(target, "aarch64-pc-windows-msvc"));
  fs.symlinkSync(path.join(outside, "release"), path.join(target, "x86_64-apple-darwin/debug"));
  assert.equal(pruneOldVersions(target, { own, home, env }).versions, 2);
  assert.deepEqual(left(target).filter((name) => !name.startsWith("e")), ["a1", "b3", "c1", "d1", "d2"]);
  assert.deepEqual(left(outside), ["e1", "e2"]);
});

test("nothing goes unless the Mac opted in and the caller holds this very slot", () => {
  for (const change of [{ optIn: false }, { env: { AC_LOCKED_CARGO_SLOT: "cargo-build-2" } }, { env: { AC_LOCKED_CARGO_SLOT: "" } }, { env: {} }]) {
    const { home, target } = slotFolder(change);
    version(target, "ardia-ui", "a1", { hours: 9 });
    version(target, "ardia-ui", "a2", { hours: 5 });
    const env = change.env ?? { AC_LOCKED_CARGO_SLOT: "cargo-build-1" };
    assert.equal(mayPruneVersions(target, { home, env }), false);
    assert.equal(pruneOldVersions(target, { own, home, env }).versions, 0);
    assert.deepEqual(left(target), ["a1", "a2"]);
  }
});

test("only a build slot's own folder counts: no other folder, no link, no empty path or missing home", () => {
  const { home, target } = slotFolder();
  assert.equal(slotOf(target, home).slot, "cargo-build-1");
  for (const name of ["warm-main", "agent-run-mine", "agent-run-cargo-build-1-old"]) {
    const other = path.join(home, "ardia/target", name);
    fs.mkdirSync(other);
    assert.equal(slotOf(other, home), null, name);
  }
  const elsewhere = path.join(root, `elsewhere-${serial++}`, "agent-run-cargo-build-2");
  version(elsewhere, "ardia-ui", "a1", { hours: 9 });
  version(elsewhere, "ardia-ui", "a2", { hours: 5 });
  const link = path.join(home, "ardia/target/agent-run-cargo-build-2");
  fs.symlinkSync(elsewhere, link);
  assert.equal(slotOf(link, home), null);
  assert.equal(slotOf(elsewhere, home), null);
  for (const [dir, where] of [["", home], [undefined, home], [target, ""], [path.join(home, "gone"), home]]) assert.equal(slotOf(dir, where), null);
  assert.throws(() => oldVersions("", { own, home }), /isn't a build slot/);
  assert.equal(pruneOldVersions(link, { own, home, env: { AC_LOCKED_CARGO_SLOT: "cargo-build-2" } }).versions, 0);
  assert.deepEqual(left(elsewhere), ["a1", "a2"]);
});

test("links inside a slot are neither followed nor removed", () => {
  const { home, target, env } = slotFolder();
  const outside = path.join(root, `outside-${serial++}`);
  const work = version(outside, "ardia-ui", "e1", { hours: 90 });
  version(target, "ardia-ui", "a1", { hours: 9 });
  version(target, "ardia-ui", "a2", { hours: 5 });
  fs.symlinkSync(work, path.join(target, "debug/build/ardia-ui/00000000000000e1"));
  fs.symlinkSync(path.join(outside, "debug/build/ardia-ui"), path.join(target, "debug/build/gpui"));
  fs.symlinkSync(path.join(outside, "debug"), path.join(target, "release"));
  fs.symlinkSync(work, path.join(target, "debug/build/ardia-ui/00000000000000a1/out/link"));
  assert.equal(pruneOldVersions(target, { own, home, env }).versions, 1);
  assert.ok(fs.existsSync(path.join(work, "out/lib.rlib")));
  assert.ok(fs.lstatSync(path.join(target, "debug/build/gpui")).isSymbolicLink());
});

const locks = spawnSync("sh", ["-c", "command -v lsof && { command -v lockf || command -v flock; }"]).status === 0;

test("a slot in use is left alone, and a build that starts during the clean-up waits for it", { skip: !locks && "needs lsof and flock" }, async () => {
  const { target, env } = slotFolder();
  version(target, "ardia-ui", "a1", { hours: 9 });
  version(target, "ardia-ui", "a2", { hours: 5 });
  const lock = path.join(target, "debug/.cargo-lock");
  const held = spawn("python3", ["-c", `import fcntl, sys, time\nf = open(${JSON.stringify(lock)})\nfcntl.flock(f, fcntl.LOCK_EX)\nprint("held", flush=True)\nsys.stdin.read()`], { stdio: ["pipe", "pipe", "inherit"] });
  await new Promise((resolve) => held.stdout.once("data", resolve));
  const busy = spawnSync(process.execPath, [cli, "--prune", target], { env, encoding: "utf8" });
  assert.equal(busy.status, 75, busy.stderr);
  assert.deepEqual(left(target), ["a1", "a2"]);
  held.stdin.end();
  await new Promise((resolve) => held.once("close", resolve));
  const listed = spawnSync(process.execPath, [cli, "--old-versions", target], { env, encoding: "utf8" });
  assert.match(listed.stdout, /lib-ardia_ui .*a1\n1 old version\(s\) not used for 2 h.*nothing deleted/);
  assert.deepEqual(left(target), ["a1", "a2"]);
  let starting = null;
  const measure = () => {
    starting = spawnSync("python3", ["-c", `import fcntl\nfcntl.flock(open(${JSON.stringify(lock)}), fcntl.LOCK_EX | fcntl.LOCK_NB)`]).status;
    return null;
  };
  assert.equal(withIdleTarget(target, (dir) => pruneOldVersions(dir, { own, home: env.HOME, env, measure })).versions, 1);
  assert.notEqual(starting, 0, "cargo can't take its lock while versions are deleted");
  assert.deepEqual(left(target), ["a2"]);
  assert.equal(spawnSync("python3", ["-c", `import fcntl\nfcntl.flock(open(${JSON.stringify(lock)}), fcntl.LOCK_EX | fcntl.LOCK_NB)`]).status, 0);
});

test("--prune through a link to a slot deletes no versions, and through the slot's own path it does", { skip: !locks && "needs lsof and flock" }, () => {
  const { home, target, env } = slotFolder();
  version(target, "ardia-ui", "a1", { hours: 9 });
  version(target, "ardia-ui", "a2", { hours: 5 });
  const link = path.join(home, "to-the-slot");
  fs.symlinkSync(target, link);
  const prune = (dir) => spawnSync(process.execPath, [cli, "--prune", dir], { env, encoding: "utf8" });
  assert.equal(prune(link).status, 0);
  assert.deepEqual(left(target), ["a1", "a2"]);
  assert.match(prune(target).stderr, /removed 1 old version/);
  assert.deepEqual(left(target), ["a2"]);
});

test("the crates come from the repository's own manifests", () => {
  const names = ownCrates(fileURLToPath(new URL("../..", import.meta.url)));
  for (const name of ["ardia-ui", "ardia-app", "gpui"]) assert.ok(names.has(name), name);
  for (const name of ["serde", "tokio"]) assert.ok(!names.has(name), name);
});

const cargo = process.env.ARDIA_TEST_REAL_CARGO === "1";

test("after a clean-up cargo finds the kept version fresh and builds the removed one again", { skip: !cargo && "needs a build Mac, where ARDIA_TEST_REAL_CARGO=1 starts cargo" }, () => {
  const { home, target, env } = slotFolder();
  const crate = path.join(root, `crate-${serial++}`);
  fs.mkdirSync(path.join(crate, "src"), { recursive: true });
  fs.writeFileSync(path.join(crate, "Cargo.toml"), '[package]\nname = "ardia-ui"\nversion = "0.0.0"\nedition = "2021"\n[features]\nextra = []\n[workspace]\n');
  fs.copyFileSync(fileURLToPath(new URL("../../rust-toolchain.toml", import.meta.url)), path.join(crate, "rust-toolchain.toml"));
  fs.writeFileSync(path.join(crate, "src/lib.rs"), "#[test]\nfn works() {}\n");
  const build = (...features) => {
    const run = spawnSync("cargo", ["test", "--offline", "--lib", ...features], { cwd: crate, env: { ...process.env, CARGO_TARGET_DIR: target, RUSTC_WRAPPER: "" }, encoding: "utf8" });
    assert.equal(run.status, 0, run.stderr);
    assert.match(run.stdout, /1 passed/);
    return /Compiling ardia-ui/.test(run.stderr);
  };
  assert.equal(build("--features", "extra"), true);
  spawnSync("sleep", ["1.1"]);
  assert.equal(build(), true);
  assert.ok(fs.existsSync(path.join(target, "debug/build/ardia-ui")), "cargo keeps each version in build/<crate>/<hash>");
  assert.equal(pruneOldVersions(target, { own, home, env, now: Date.now() + 3 * HOUR }).versions, 1);
  assert.equal(build(), false, "the newest version is still fresh");
  assert.equal(build("--features", "extra"), true, "the removed one compiles again");
});
