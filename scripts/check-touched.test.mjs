import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { appendFileSync, chmodSync, closeSync, constants, copyFileSync, existsSync, mkdirSync, mkdtempSync, openSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import "./lib/scratch-git.mjs";

process.env.GIT_CONFIG_NOSYSTEM = "1";

const scripts = dirname(fileURLToPath(import.meta.url));
const root = realpathSync(mkdtempSync(join(tmpdir(), "check-touched-")));
test.after(() => rmSync(root, { recursive: true, force: true }));

const author = ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgSign=false", "-c", "tag.gpgSign=false"];
const fakeBin = join(root, "bin");
mkdirSync(fakeBin);
writeFileSync(join(fakeBin, "cargo"), '#!/bin/sh\necho "cargo $*" >> "${FAKE_CARGO_LOG:-/dev/null}"\n');
chmodSync(join(fakeBin, "cargo"), 0o755);
let fixtures = 0;

function quietEnv(extra = {}) {
  const env = { ...process.env, GPUI_CHECKS_RUNTIME_SHADERS: "0", ...extra };
  if (!("CI" in extra)) delete env.CI;
  return env;
}

const gitResult = (directory, args) => spawnSync("git", ["-C", directory, ...author, ...args], { encoding: "utf8", env: quietEnv() });

function rustGit(directory, ...args) {
  const result = gitResult(directory, args);
  assert.equal(result.status, 0, `git ${args.join(" ")}: ${result.stderr}`);
  return result.stdout.trim();
}

function write(directory, path, text) {
  mkdirSync(dirname(join(directory, path)), { recursive: true });
  writeFileSync(join(directory, path), text);
}

function commitFile(directory, path, text) {
  mkdirSync(dirname(join(directory, path)), { recursive: true });
  appendFileSync(join(directory, path), text);
  rustGit(directory, "add", path);
  rustGit(directory, "commit", "-q", "-m", path);
}

function rustFixture() {
  const base = join(root, `repo-${++fixtures}`);
  const tree = join(base, "tree");
  const origin = join(base, "origin.git");
  for (const path of ["check.sh", "lib/current-copy.sh", "lib/runtime-shaders.sh", "lib/rust-format.sh", "dev/agent/deadline"]) {
    mkdirSync(dirname(join(tree, "scripts", path)), { recursive: true });
    copyFileSync(join(scripts, path), join(tree, "scripts", path));
  }
  write(tree, "Cargo.toml", "[workspace]\n");
  for (const crate of ["ui", "state"]) {
    write(tree, `crates/${crate}/Cargo.toml`, "[package]\n");
    write(tree, `crates/${crate}/src/lib.rs`, `pub fn ${crate.replace("-", "_")}() {}\n`);
  }
  execFileSync("git", ["init", "-q", "--bare", "-b", "main", origin], { env: quietEnv() });
  rustGit(tree, "init", "-q", "-b", "main");
  rustGit(tree, "add", ".");
  rustGit(tree, "commit", "-q", "-m", "init");
  rustGit(tree, "remote", "add", "origin", origin);
  rustGit(tree, "push", "-q", "-u", "origin", "main");
  rustGit(tree, "switch", "-q", "-c", "topic");
  return { base, tree, origin };
}

function checks(directory, args, { log } = {}) {
  const extra = { PATH: `${fakeBin}:${process.env.PATH}`, GPUI_CHECKS_HERE: "1" };
  if (log) extra.FAKE_CARGO_LOG = log;
  return spawnSync(join(directory, "scripts/check.sh"), args, { cwd: directory, encoding: "utf8", env: quietEnv(extra) });
}

function scopeOf(directory) {
  const result = checks(directory, ["--print-touched"]);
  assert.equal(result.status, 0, result.stderr);
  return { crates: result.stdout.trim().split(",").sort(), said: result.stderr };
}

function fixtureWithNewerChecksOnMain() {
  const fixture = rustFixture();
  const { base, tree } = fixture;
  const old = join(base, "old");
  rustGit(tree, "worktree", "add", "-q", "-b", "old-branch", old, "origin/main");
  rustGit(tree, "switch", "-q", "main");
  appendFileSync(join(tree, "scripts/check.sh"), ":\n");
  rustGit(tree, "commit", "-q", "-am", "newer check");
  rustGit(tree, "push", "-q", "origin", "main");
  rustGit(tree, "switch", "-q", "topic");
  rustGit(tree, "merge", "-q", "--no-edit", "main");
  return { ...fixture, old };
}

test("a stacked branch tests only its own crates, and says when it can't find its base", () => {
  const { tree } = rustFixture();
  rustGit(tree, "switch", "-q", "-c", "stack-base");
  commitFile(tree, "crates/state/src/lib.rs", "pub fn base_change() {}\n");
  rustGit(tree, "push", "-q", "origin", "stack-base");
  rustGit(tree, "switch", "-q", "-c", "layer");
  commitFile(tree, "crates/ui/src/lib.rs", "pub fn layer_change() {}\n");
  const unstacked = scopeOf(tree);
  assert.deepEqual(unstacked.crates, ["state", "ui"]);

  rustGit(tree, "config", "branch.layer.ardiaBase", "stack-base");
  const stacked = scopeOf(tree);
  assert.deepEqual(stacked.crates, ["ui"]);
  assert.match(stacked.said, new RegExp(`measuring against origin/stack-base at ${rustGit(tree, "rev-parse", "--short=10", "stack-base")}`));
  rustGit(tree, "tag", "layer");
  assert.deepEqual(scopeOf(tree), stacked);

  rustGit(tree, "config", "branch.layer.ardiaBase", "gone");
  const missing = scopeOf(tree);
  assert.deepEqual(missing.crates, ["state", "ui"]);
  assert.match(missing.said, /measuring against origin\/main: branch\.layer\.ardiaBase names gone, but origin\/gone isn't here/);
});

test("check.sh refuses an unknown step before it runs any step", () => {
  const { tree } = rustFixture();
  commitFile(tree, "crates/ui/src/lib.rs", "pub fn unknown_step() {}\n");
  const log = join(tree, "cargo.log");
  for (const args of [["schema"], ["--touched", "fmt", "clippy", "test", "schema"], ["--crates", "ui", "fmt", "bogus"], ["fmt", "--touched"]]) {
    const result = checks(tree, args, { log });
    assert.equal(result.status, 64, args.join(" "));
    assert.match(result.stderr, /check: no step '[^']+' \(fmt lint check clippy test bundle attached dialogs apphost\); nothing ran/, args.join(" "));
    assert.doesNotMatch(result.stdout, /==> /, args.join(" "));
    assert.equal(existsSync(log), false, args.join(" "));
  }
});

test("touched Clippy scopes the pre-push check while workspace Clippy covers all crates", () => {
  const { tree } = rustFixture();
  commitFile(tree, "crates/ui/src/lib.rs", "pub fn more() {}\n");
  const log = join(tree, "cargo.log");
  assert.equal(checks(tree, ["--touched", "clippy"], { log }).status, 0);
  assert.match(readFileSync(log, "utf8"), /^cargo clippy --locked --no-deps -p ui( -p test-features)? --all-targets --/m);
  assert.equal(checks(tree, ["clippy"], { log }).status, 0);
  assert.match(readFileSync(log, "utf8"), /cargo clippy .* -p state .* -p ui /);
});

test("a test lane stopped mid-selection starts no further selection and leaves none running", () => {
  const { base, tree } = rustFixture();
  const lane = join(base, "lane");
  const bin = join(lane, "bin");
  mkdirSync(bin, { recursive: true });
  for (const fifo of ["gap", "next", "never"]) execFileSync("mkfifo", [join(lane, fifo)]);
  writeFileSync(join(bin, "cargo"), `#!/bin/sh
case "$*" in
  *"--skip race_lab::"*)
    echo $$ >> "$LANE/pids"
    ps -o ppid= -p "$PPID" | tr -d ' ' > "$LANE/lane"
    kill -TERM "$(cat "$LANE/main.pid")"
    read gap < "$LANE/gap" ;;
  *--bins*)
    echo $$ >> "$LANE/pids"
    echo up > "$LANE/next"
    read never < "$LANE/never" ;;
esac
exit 0
`);
  writeFileSync(join(bin, "pgrep"), `#!/bin/sh
echo $$ >> "$LANE/helpers"
found=$("$REAL_PGREP" "$@")
if [ "$2" = "$(cat "$LANE/lane" 2>/dev/null)" ]; then echo go > "$LANE/gap"; read up < "$LANE/next"; fi
[ -z "$found" ] || echo "$found"
`);
  chmodSync(join(bin, "cargo"), 0o755);
  chmodSync(join(bin, "pgrep"), 0o755);
  const realPgrep = execFileSync("sh", ["-c", "command -v pgrep"], { encoding: "utf8" }).trim();
  const env = quietEnv({ PATH: `${bin}:${process.env.PATH}`, GPUI_CHECKS_HERE: "1", LANE: lane, REAL_PGREP: realPgrep });
  const alive = (pid) => {
    try {
      process.kill(pid, 0);
      return true;
    } catch {
      return false;
    }
  };
  const started = () => (existsSync(join(lane, "pids")) ? readFileSync(join(lane, "pids"), "utf8").split("\n").filter(Boolean).map(Number) : []);
  try {
    const result = spawnSync("bash", ["-c", 'echo $$ > "$LANE/main.pid"; exec "$0" --crates ui test', join(tree, "scripts/check.sh")], { cwd: tree, encoding: "utf8", env, timeout: 60000, killSignal: "SIGKILL" });
    assert.equal(result.status, 143, result.stderr);
    assert.deepEqual(started().filter(alive), [], "a selection the lane started while it was being stopped is still running");
  } finally {
    const helpers = existsSync(join(lane, "helpers")) ? readFileSync(join(lane, "helpers"), "utf8").split("\n").filter(Boolean).map(Number) : [];
    for (const pid of [...started(), ...helpers].filter(alive)) process.kill(pid, "SIGKILL");
    for (const fifo of ["gap", "next", "never"]) closeSync(openSync(join(lane, fifo), constants.O_RDWR | constants.O_NONBLOCK));
  }
});

test("a manifest change among thousands of crate changes still tests every crate", () => {
  const { tree } = rustFixture();
  for (let index = 0; index < 3000; index += 1) {
    write(tree, `crates/ui/src/generated_${index}.rs`, `pub fn generated_${index}() {}\n`);
  }
  write(tree, "Cargo.lock", "# lock\n");
  rustGit(tree, "add", "-A");
  rustGit(tree, "commit", "-q", "-m", "many");
  assert.deepEqual(scopeOf(tree).crates, ["all"]);
});

test("an old copy refuses to run by itself, outside CI", () => {
  const { tree, old } = fixtureWithNewerChecksOnMain();
  const run = (directory, extra = {}) =>
    spawnSync(join(directory, "scripts/check.sh"), ["--print-touched"], { cwd: directory, encoding: "utf8", env: quietEnv(extra) });
  const refused = run(old);
  assert.equal(refused.status, 65);
  assert.match(refused.stderr, /scripts\/check\.sh: this is an old copy; origin\/main has a newer one/);
  assert.equal(run(old, { CI: "true" }).status, 0);
  assert.equal(run(tree).status, 0);
});

test("an old copy still refuses when SDKROOT or DEVELOPER_DIR names a missing path, without passing them to git", () => {
  const { old } = fixtureWithNewerChecksOnMain();
  const realGit = spawnSync("sh", ["-c", "command -v git"], { encoding: "utf8" }).stdout.trim();
  const guardBin = join(root, "guard-git-bin");
  const leaked = join(root, "guard-git-leaked");
  rmSync(leaked, { force: true });
  mkdirSync(guardBin, { recursive: true });
  writeFileSync(
    join(guardBin, "git"),
    [
      "#!/bin/sh",
      'if [ -n "${SDKROOT:-}" ] || [ -n "${DEVELOPER_DIR:-}" ] || [ -n "${TOOLCHAINS:-}" ]; then',
      `  printf '%s\\n' "$*" >> ${JSON.stringify(leaked)}`,
      '  echo "git received Apple SDK env" >&2',
      "  exit 64",
      "fi",
      "unset SDKROOT DEVELOPER_DIR TOOLCHAINS",
      `exec ${JSON.stringify(realGit)} "$@"`,
      "",
    ].join("\n"),
  );
  chmodSync(join(guardBin, "git"), 0o755);
  const refused = spawnSync(join(old, "scripts/check.sh"), ["--print-touched"], {
    cwd: old,
    encoding: "utf8",
    env: quietEnv({
      PATH: `${guardBin}:${process.env.PATH}`,
      SDKROOT: "/sdk/MacOSX.sdk",
      DEVELOPER_DIR: "/no/such/Developer",
      TOOLCHAINS: "com.example.missing",
    }),
  });
  assert.equal(existsSync(leaked), false, "git must never receive SDKROOT, DEVELOPER_DIR, or TOOLCHAINS");
  assert.equal(refused.status, 65, refused.stderr);
  assert.match(refused.stderr, /scripts\/check\.sh: this is an old copy; origin\/main has a newer one/);
});

test("an old copy is still recognised when a merge took another branch's version of the script", () => {
  const fixture = rustFixture();
  const { base, tree } = fixture;
  const initial = rustGit(tree, "rev-parse", "HEAD");
  rustGit(tree, "switch", "-q", "main");
  appendFileSync(join(tree, "scripts/check.sh"), ":\n");
  rustGit(tree, "commit", "-q", "-am", "version B on main");
  const onB = join(base, "on-b");
  rustGit(tree, "worktree", "add", "-q", "--detach", onB, "HEAD");
  rustGit(tree, "switch", "-q", "-c", "side", initial);
  appendFileSync(join(tree, "scripts/check.sh"), "true\n");
  rustGit(tree, "commit", "-q", "-am", "version C on a side branch");
  rustGit(tree, "switch", "-q", "main");
  gitResult(tree, ["merge", "-q", "--no-edit", "side"]);
  rustGit(tree, "checkout", "side", "--", "scripts/check.sh");
  rustGit(tree, "commit", "-q", "-am", "merge side, keeping C");
  rustGit(tree, "push", "-q", "origin", "main");
  const refused = spawnSync(join(onB, "scripts/check.sh"), ["--print-touched"], { cwd: onB, encoding: "utf8", env: quietEnv() });
  assert.equal(refused.status, 65, refused.stderr);
});

test("an old copy is recognised when its version only ever existed as a merge resolution", () => {
  const fixture = rustFixture();
  const { base, tree } = fixture;
  const initial = rustGit(tree, "rev-parse", "HEAD");
  rustGit(tree, "switch", "-q", "main");
  appendFileSync(join(tree, "scripts/check.sh"), ":\n");
  rustGit(tree, "commit", "-q", "-am", "version B on main");
  rustGit(tree, "switch", "-q", "-c", "side", initial);
  appendFileSync(join(tree, "scripts/check.sh"), "true\n");
  rustGit(tree, "commit", "-q", "-am", "version C on a side branch");
  rustGit(tree, "switch", "-q", "main");
  gitResult(tree, ["merge", "-q", "--no-edit", "side"]);
  appendFileSync(join(tree, "scripts/check.sh"), "true\n");
  writeFileSync(join(tree, "scripts/check.sh"), readFileSync(join(tree, "scripts/check.sh"), "utf8").replace(/^(<<<<<<<|=======|>>>>>>>).*\n/gm, ""));
  rustGit(tree, "commit", "-q", "-am", "merge side with a resolution of its own");
  const onResolution = join(base, "on-resolution");
  rustGit(tree, "worktree", "add", "-q", "--detach", onResolution, "HEAD");
  rustGit(tree, "switch", "-q", "-c", "replacement", initial);
  appendFileSync(join(tree, "scripts/check.sh"), "false || true\n");
  rustGit(tree, "commit", "-q", "-am", "version F on another branch");
  rustGit(tree, "switch", "-q", "main");
  gitResult(tree, ["merge", "-q", "--no-edit", "replacement"]);
  rustGit(tree, "checkout", "replacement", "--", "scripts/check.sh");
  rustGit(tree, "commit", "-q", "-am", "merge the replacement, keeping F");
  rustGit(tree, "push", "-q", "origin", "main");
  const refused = spawnSync(join(onResolution, "scripts/check.sh"), ["--print-touched"], { cwd: onResolution, encoding: "utf8", env: quietEnv() });
  assert.equal(refused.status, 65, refused.stderr);
});
