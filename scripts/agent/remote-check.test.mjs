import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import "../lib/scratch-git.mjs";
import { withKernelLock } from "../lib/worktree-deps.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const canLock = process.platform !== "win32" && spawnSync("bash", ["-c", "command -v lockf || command -v flock"]).status === 0;
const options = { skip: !canLock && "needs lockf or flock" };

function fixture(t) {
  const scratch = mkdtempSync(join(tmpdir(), "remote-check-"));
  t.after(() => rmSync(scratch, { recursive: true, force: true }));
  const [repo, origin, bin, remotes, sshLog, cargoLog] = ["repo", "origin.git", "bin", "remotes", "ssh.log", "cargo.log"].map((name) => join(scratch, name));
  const git = (...args) => execFileSync("git", ["-C", repo, "-c", "user.name=t", "-c", "user.email=t@t", ...args], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
  const program = (path, text) => {
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, text);
    chmodSync(path, 0o755);
  };
  for (const name of ["remote-check", "run", "locked", "build-folders", "build-folders-lib.mjs", "reclaim-lib.mjs", "warm-main", "warm-main-lib.mjs", "old-versions.mjs", "disk-guard.mjs", "free-space.mjs"]) {
    mkdirSync(join(repo, "scripts", "agent"), { recursive: true });
    copyFileSync(join(here, name), join(repo, "scripts", "agent", name));
  }
  cpSync(join(here, "..", "lib"), join(repo, "scripts", "lib"), { recursive: true, filter: (path) => !path.endsWith(".test.mjs") });
  copyFileSync(join(here, "..", "gpui-checks.sh"), join(repo, "scripts", "gpui-checks.sh"));
  writeFileSync(join(repo, "Cargo.toml"), "[workspace]\n");
  for (const crate of ["ardia-ui", "ardia-state"]) {
    mkdirSync(join(repo, "crates", crate), { recursive: true });
    writeFileSync(join(repo, "crates", crate, "lib.rs"), "pub fn first() {}\n");
  }
  execFileSync("git", ["init", "-q", "--bare", "-b", "main", origin]);
  git("init", "-q", "-b", "main");
  git("add", ".");
  git("commit", "-q", "-m", "init");
  git("remote", "add", "origin", origin);
  git("push", "-q", "-u", "origin", "main");
  git("switch", "-q", "-c", "topic");
  const cargo = `#!/bin/bash
mkdir -p "$CARGO_TARGET_DIR/debug" && : > "$CARGO_TARGET_DIR/CACHEDIR.TAG"
echo "$AC_LOCKED_CARGO_SLOT|$CARGO_TARGET_DIR|$*" >> "${cargoLog}"
cat crates/ardia-ui/lib.rs
[ -z "$FAKE_CARGO_SLEEP" ] || { sleep "$FAKE_CARGO_SLEEP"; cat crates/ardia-ui/lib.rs; }
[ -z "$FAKE_CARGO_ERROR" ] || { echo "$FAKE_CARGO_ERROR" >&2; exit 101; }
`;
  program(join(bin, "ssh"), `#!/bin/bash
echo "$*" >> "${sshLog}"
while [ $# -gt 0 ]; do
  case "$1" in -o | -F | -O) shift 2 ;; -*) shift ;; *) break ;; esac
done
target=$1
shift
case " $FAKE_DOWN " in *" $target "*) echo "ssh: connect to host $target port 22: Connection refused" >&2; exit 255 ;; esac
[ $# -gt 0 ] || exit 1
if [ -n "$FAKE_CUT" ] && [ "$*" = "bash -s" ]; then
  script=$(cat)
  case $script in *"nohup bash"*) ;; *) exit 255 ;; esac
  cd "${remotes}/$target" || exit 255
  HOME=$PWD AC_LOCK_ROOT=$PWD/locks bash -c "$script" >/dev/null 2>&1 &
  until [ -s "${cargoLog}" ]; do sleep 0.05; done
  exit 255
fi
export HOME="${remotes}/$target" PATH="$(git --exec-path):$PATH" AC_LOCK_ROOT="${remotes}/$target/locks"
cd "$HOME" || exit 255
exec bash -c "$*"
`);
  program(join(bin, "df"), `#!/bin/bash\nfree=\${FAKE_FREE:-100}\n[ "\${HOME##*/}" != "$FAKE_FULL" ] || free=24
[ -z "$FAKE_FULL_WHILE_KEPT" ] || [ ! -d "$HOME/ardia/target/agent-run-warm-check" ] || free=24\nprintf 'Filesystem 1024-blocks Used Available\\ndisk 1 1 %s\\n' $((free * 1048576))\n`);
  const mac = (name) => {
    const home = join(remotes, name);
    mkdirSync(join(home, "locks"), { recursive: true });
    execFileSync("git", ["clone", "-q", origin, join(home, "ardia")]);
    program(join(home, ".cargo", "bin", "cargo"), cargo);
    return home;
  };
  const env = (extra = {}) => {
    const out = { ...process.env, PATH: `${bin}:${process.env.PATH}`, XDG_CACHE_HOME: join(scratch, "a cache"), ARDIA_WARM_CHECK_FREE_GB: "0", AC_CARGO_FLOOR_GB: "0", AC_CARGO_BUILD_SLOTS: "1", AC_CARGO_CHECK_SLOTS: "1", AC_CARGO_CAP_FILE: join(scratch, "none"), AC_OWNER_MAC_MARKER: join(scratch, "none"), RUSTC_WRAPPER: "", ARDIA_WARM_SEED: "0", ARDIA_TIDY_TARGET: "0", GPUI_CHECKS_RUNTIME_SHADERS: "0", AC_REMOTE_CHECK_HOSTS: "one two", ...extra };
    for (const name of Object.keys(out)) if (!(name in extra) && (/^AC_LOCKED_/.test(name) || ["CI", "GPUI_CHECKS_HERE", "AC_RUN_REMOTE_REPO", "AC_LOCK_ROOT", "AC_REMOTE_CHECK_MIN_FREE_GB", "GIT_SSH_COMMAND", "GIT_SSH"].includes(name))) delete out[name];
    return out;
  };
  const check = (args = [], extra = {}) => spawnSync(join(repo, "scripts", "agent", "remote-check"), args, { cwd: repo, env: env(extra), encoding: "utf8", timeout: 60_000 });
  const log = (path) => (existsSync(path) ? readFileSync(path, "utf8").trim().split("\n").filter(Boolean) : []);
  const edit = (crate, text) => writeFileSync(join(repo, "crates", crate, "lib.rs"), text);
  return { scratch, repo, git, mac, env, check, edit, program, cargo: () => log(cargoLog), ssh: () => log(sshLog) };
}

test("it checks the crates the branch changed, committed or not, and nothing when none did", options, (t) => {
  const f = fixture(t);
  f.mac("one");
  const nothing = f.check();
  assert.equal(nothing.status, 0, nothing.stderr);
  assert.match(nothing.stderr, /no crate changed since origin\/main/);
  assert.deepEqual(f.ssh(), [], "no Mac is asked for nothing");
  f.edit("ardia-state", "pub fn committed() {}\n");
  f.git("commit", "-q", "-a", "-m", "state");
  f.edit("ardia-ui", "pub fn uncommitted() {}\n");
  const both = f.check([], { AC_REMOTE_CHECK_HOSTS: "one" });
  assert.equal(both.status, 0, both.stderr);
  assert.match(both.stdout, /^pub fn uncommitted\(\) \{\}$/m, "the uncommitted edit is checked there");
  assert.match(f.cargo()[0], /^cargo-check-1\|.*\/one\/ardia\/target\/agent-run-warm-check\|check --locked --tests --message-format=short -p ardia-test-features -p ardia-state -p ardia-ui$/);
  const named = f.check(["-p", "ardia-ui", "--host", "one"]);
  assert.equal(named.status, 0, named.stderr);
  assert.match(f.cargo()[1], /-p ardia-test-features -p ardia-ui$/);
  const all = f.check(["-p", "all", "--host", "one"]);
  assert.equal(all.status, 0, all.stderr);
  assert.match(f.cargo()[2], /--message-format=short --workspace$/);
});

test("the next check writes only the files that differ, so cargo reuses the rest", options, (t) => {
  const f = fixture(t);
  const home = f.mac("one");
  const kept = join(home, ".cache", "ardia-warm-check", "tree");
  const written = (crate) => statSync(join(kept, "crates", crate, "lib.rs"), { bigint: true }).mtimeNs;
  f.edit("ardia-ui", "pub fn second() {}\n");
  writeFileSync(join(f.repo, "crates", "ardia-ui", "new.rs"), "\n");
  const first = f.check(["--host", "one"]);
  assert.equal(first.status, 0, first.stderr);
  assert.ok(existsSync(join(kept, "crates", "ardia-ui", "new.rs")));
  const before = { ui: written("ardia-ui"), state: written("ardia-state") };
  f.edit("ardia-ui", "pub fn third() {}\n");
  rmSync(join(f.repo, "crates", "ardia-ui", "new.rs"));
  writeFileSync(join(kept, "left-behind.txt"), "");
  execFileSync("touch", [join(kept, "crates", "ardia-state", "lib.rs")]);
  const touched = written("ardia-state");
  const second = f.check(["--host", "one"]);
  assert.equal(second.status, 0, second.stderr);
  assert.match(second.stdout, /^pub fn third\(\) \{\}$/m);
  assert.ok(written("ardia-ui") > before.ui, "the edited file is new to cargo");
  assert.equal(written("ardia-state"), touched, "a file with the same content keeps its time, even one with a stale index entry");
  assert.equal(existsSync(join(kept, "crates", "ardia-ui", "new.rs")), false);
  assert.equal(existsSync(join(kept, "left-behind.txt")), false);
  assert.equal(execFileSync("git", ["-C", join(home, "ardia"), "for-each-ref", "refs/agent-check"], { encoding: "utf8" }), "");
  assert.equal(execFileSync("ls", ["-A", join(home, ".cache", "ardia-agent-run")], { encoding: "utf8" }), "", "the run's own folder is gone");
  rmSync(join(kept, ".git"));
  const repaired = f.check(["--host", "one"]);
  assert.equal(repaired.status, 0, repaired.stderr);
  assert.match(repaired.stdout, /third/, "a broken checkout is made again");
});

test("a compiler error comes back with cargo's own status", options, (t) => {
  const f = fixture(t);
  f.mac("one");
  const failed = f.check(["-p", "ardia-ui", "--host", "one"], { FAKE_CARGO_ERROR: "crates/ardia-ui/lib.rs:1:1: error[E0425]: cannot find value `x`" });
  assert.equal(failed.status, 101, failed.stderr);
  assert.match(failed.stderr, /^crates\/ardia-ui\/lib\.rs:1:1: error\[E0425\]/m);
  assert.doesNotMatch(failed.stderr, /no build Mac/);
});

test("every SSH call after the first shares its connection, the push too, even with a space in the cache path", options, (t) => {
  const f = fixture(t);
  f.mac("one");
  assert.equal(f.check(["-p", "ardia-ui"], { AC_REMOTE_CHECK_HOSTS: "one" }).status, 0);
  const calls = f.ssh();
  assert.ok(calls.every((call) => call.includes(`ControlPath="${join(f.scratch, "a cache", "ardia-ssh", "one")}"`)), calls.join("\n"));
  for (const call of calls) assert.ok(call.startsWith("-F none ") || call.includes("ControlMaster=auto"), `reads the SSH config again: ${call}`);
  assert.ok(calls.some((call) => call.startsWith("-F none ") && /transfer\.hideRefs=refs\/ .* receive-pack/.test(call)), "the push lists main's refs only, not the thousands a build Mac has");
});

test("it takes the first Mac with a free slot and says why it skipped the others", options, (t) => {
  const f = fixture(t);
  const [one, two] = [f.mac("one"), f.mac("two")];
  const pick = (extra) => {
    const result = f.check(["-p", "ardia-ui", "--wait", "1"], extra);
    return { ...result, mac: result.stderr.match(/running it on (\w+)/)?.[1] };
  };
  assert.equal(pick().mac, "one");
  const full = pick({ FAKE_FULL: "one" });
  assert.equal(full.mac, "two");
  assert.match(full.stderr, /skipped one: only 24 GB is free there, and a check needs 35/);
  const down = pick({ FAKE_DOWN: "one" });
  assert.equal(down.mac, "two");
  assert.match(down.stderr, /skipped one: it can't be reached \(ssh: connect to host one port 22: Connection refused\)/);
  writeFileSync(join(one, "locks", "ac-perflab.holder"), `pid ${process.pid} since now\n`);
  const timing = pick();
  assert.equal(timing.mac, "two");
  assert.match(timing.stderr, /skipped one: a timing run holds it/);
  rmSync(join(one, "locks", "ac-perflab.holder"));
  f.program(join(one, ".config", "ardia", "build-gate"), '#!/bin/sh\n[ "$1" != ask ] || { echo "held by ops for $2"; exit 75; }\n');
  const held = pick({ AC_LOCKED_AS: "someone else" });
  assert.equal(held.mac, "two");
  assert.match(held.stderr, /skipped one: it takes no new runs now: held by ops for someone else/);
  rmSync(join(one, ".config"), { recursive: true });
  const occupy = (home) => {
    for (const slot of ["cargo-check-1", "cargo-build-1"]) {
      mkdirSync(join(home, "locks", `ac-${slot}.lock`));
      writeFileSync(join(home, "locks", `ac-${slot}.holder`), `pid ${process.pid} since now in here: cargo test\n`);
    }
  };
  occupy(one);
  assert.equal(pick().mac, "two");
  occupy(two);
  const busy = pick();
  assert.equal(busy.status, 75);
  assert.equal(busy.mac, "one", "it waits on the first Mac when every slot is taken");
  assert.match(busy.stderr, /every cargo slot on one, or the checkout that --warm runs share, stayed busy for 1s/);
  assert.match(busy.stderr, /no build Mac finished this check, and nothing was compiled here/);
});

test("without a build Mac it exits 75, names the way out and never runs cargo here", options, (t) => {
  const f = fixture(t);
  const result = f.check(["-p", "ardia-ui"], { FAKE_DOWN: "one two" });
  assert.equal(result.status, 75);
  assert.match(result.stderr, /skipped one: .*\n.*skipped two: /);
  assert.match(result.stderr, /Try again later, name a Mac with --host, or let CI do it: scripts\/agent\/run --ci/);
  assert.deepEqual(f.cargo(), []);
  assert.equal(f.check(["-p", "ardia-ui", "--host", "one"], { FAKE_DOWN: "one" }).status, 75);
});

test("a check that outlasts --timeout is stopped there and gives its slot back", options, (t) => {
  const f = fixture(t);
  const home = f.mac("one");
  const result = f.check(["-p", "ardia-ui", "--host", "one", "--timeout", "2"], { FAKE_CARGO_SLEEP: "30" });
  assert.equal(result.status, 75, result.stderr);
  assert.match(result.stderr, /it didn't end within 2s/);
  assert.equal(existsSync(join(home, "locks", "ac-cargo-check-1.holder")), false);
  assert.equal(f.check(["-p", "ardia-ui", "--host", "one"]).status, 0, "the next check gets the slot and the checkout");
});

test("a check whose connection dropped still stops at --timeout, and frees the checkout and the slot", options, (t) => {
  const f = fixture(t);
  f.mac("one");
  const cut = f.check(["-p", "ardia-ui", "--host", "one", "--timeout", "3"], { FAKE_CUT: "1", FAKE_CARGO_SLEEP: "300" });
  assert.equal(cut.status, 75, cut.stderr);
  assert.match(cut.stderr, /lost touch with one/);
  const next = f.check(["-p", "ardia-ui", "--host", "one", "--wait", "30"]);
  assert.equal(next.status, 0, next.stderr);
  assert.equal(f.cargo().length, 2);
});

test("a Mac whose kept checkout is in use counts as busy, even with a free cargo slot", options, (t) => {
  const f = fixture(t);
  const [one] = [f.mac("one"), f.mac("two")];
  const kept = join(one, ".cache", "ardia-warm-check");
  mkdirSync(kept, { recursive: true });
  const result = withKernelLock(join(kept, "lock"), () => f.check(["-p", "ardia-ui", "--wait", "1"]));
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stderr, /running it on two/);
  assert.match(f.check(["-p", "ardia-ui"]).stderr, /running it on one/, "it is ready again once the lock is free");
});

test("a Mac short on space gives up the kept build folder before it is skipped", { skip: process.platform !== "darwin" && "needs lsof and lockf" }, (t) => {
  const f = fixture(t);
  const home = f.mac("one");
  const target = join(home, "ardia", "target", "agent-run-warm-check");
  const space = { AC_REMOTE_CHECK_HOSTS: "one", AC_REMOTE_CHECK_MIN_FREE_GB: "1000000", FAKE_FREE: "2000000" };
  assert.equal(f.check(["-p", "ardia-ui"], space).status, 0);
  writeFileSync(join(target, "from-the-first-check"), "");
  const second = f.check(["-p", "ardia-ui"], { ...space, FAKE_FULL_WHILE_KEPT: "1" });
  assert.equal(second.status, 0, second.stderr);
  assert.equal(existsSync(join(target, "from-the-first-check")), false);
  assert.equal(f.check(["-p", "ardia-ui", "--host", "one"], { ARDIA_WARM_CHECK_FREE_GB: "1000000" }).status, 0);
  assert.equal(existsSync(target), false, "a run that leaves the disk short deletes the folder when it ends");
});

test("two checks on one Mac take turns in its checkout", options, async (t) => {
  const f = fixture(t);
  f.mac("one");
  const args = ["-p", "ardia-ui", "--host", "one", "--wait", "30"];
  f.edit("ardia-ui", "pub fn holder() {}\n");
  const holder = spawn(join(f.repo, "scripts", "agent", "remote-check"), args, { cwd: f.repo, env: f.env({ FAKE_CARGO_SLEEP: "2" }) });
  let seen = "";
  const ended = new Promise((resolve) => holder.on("close", resolve));
  const building = new Promise((resolve) => holder.stdout.on("data", (chunk) => resolve((seen += chunk))));
  await Promise.race([building, ended]);
  f.edit("ardia-ui", "pub fn waiter() {}\n");
  const waiter = f.check(args);
  assert.equal(waiter.status, 0, waiter.stderr);
  assert.match(waiter.stdout, /waiter/);
  assert.equal(await ended, 0);
  assert.equal(seen, "pub fn holder() {}\n".repeat(2), "the second snapshot didn't replace the first one's files under cargo");
});

test("bad arguments stop before anything is sent", options, (t) => {
  const f = fixture(t);
  for (const args of [["-p"], ["-p", "a b"], ["-p", "--all"], ["--host", "-oProxyCommand=x"], ["--wait", "soon"], ["--here", "-p", "ardia-ui"], ["other"]]) assert.equal(f.check(args).status, 64, args.join(" "));
  for (const args of [["--warm"], ["--host", "one", "--warm", "--artifact", "x"], ["--host", "one", "--warm", "--fail-on-revert", "scripts"]]) {
    const result = spawnSync(join(f.repo, "scripts", "agent", "run"), [...args, "--", "true"], { cwd: f.repo, env: f.env(), encoding: "utf8" });
    assert.equal(result.status, 64, result.stderr);
    assert.match(result.stderr, /--warm keeps a checkout on another Mac/);
  }
  assert.deepEqual(f.ssh(), []);
  assert.match(f.check(["--help"]).stdout, /--host HOST/);
});
