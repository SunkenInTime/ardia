import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import "../lib/scratch-git.mjs";

const repo = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const root = realpathSync(mkdtempSync(join(tmpdir(), "check-fast-shaders-")));
test.after(() => rmSync(root, { recursive: true, force: true }));

const bin = join(root, "bin");
mkdirSync(bin, { recursive: true });

function tool(directory, name, body) {
  writeFileSync(join(directory, name), `#!/bin/sh\n${body}\n`);
  chmodSync(join(directory, name), 0o755);
}

function makeTree(name, crates) {
  const tree = join(root, name);
  mkdirSync(join(tree, "scripts/build"), { recursive: true });
  mkdirSync(join(tree, "tools/checks"), { recursive: true });
  mkdirSync(join(tree, "scripts", "lib"), { recursive: true });
  copyFileSync(join(repo, "scripts/build/check-fast.sh"), join(tree, "scripts/build/check-fast.sh"));
  copyFileSync(join(repo, "scripts", "lib", "runtime-shaders.sh"), join(tree, "scripts", "lib", "runtime-shaders.sh"));
  copyFileSync(join(repo, "scripts", "lib", "rust-format.sh"), join(tree, "scripts", "lib", "rust-format.sh"));
  tool(join(tree, "tools/checks"), "lint-patterns.sh", 'echo "patterns: 0 findings"');
  writeFileSync(join(tree, "tools/checks/lint-render-reach.mjs"), 'console.log("reach: 0 findings");\n');
  for (const crate of crates) mkdirSync(join(tree, "crates", crate), { recursive: true });
  return tree;
}

const gpuiTree = makeTree("gpui", ["theme", "state", "ui", "app"]);
const plainTree = makeTree("plain", ["theme", "state"]);

const dependency = (name, extra = {}) => ({ name, rename: null, kind: null, target: null, optional: false, ...extra });
const member = (name, features, dependencies) => ({ name, features: Object.fromEntries(features.map((feature) => [feature, []])), dependencies });
const metadataFile = join(root, "metadata.json");
writeFileSync(metadataFile, JSON.stringify({
  packages: [
    member("state", ["test-hooks"], []),
    member("theme", ["test-hooks"], []),
    member("ui", [], [
      dependency("gpui"),
      dependency("gpui_macos", { target: 'cfg(target_os = "macos")' }),
      dependency("gpui_platform", { kind: "dev", target: 'cfg(target_os = "macos")' }),
    ]),
    member("app", [], [dependency("ui"), dependency("gpui_platform"), dependency("gpui_macos", { target: 'cfg(target_os = "macos")' })]),
    member("gpui", ["default"], []),
    member("gpui_apple", ["default", "runtime_shaders"], [dependency("gpui")]),
    member("gpui_macos", ["default", "runtime_shaders"], [dependency("gpui"), dependency("gpui_apple")]),
    member("gpui_platform", ["default", "runtime_shaders"], [dependency("gpui"), dependency("gpui_macos")]),
  ],
}));

tool(bin, "cargo", [
  'echo "cargo $*" >> "$FAKE_LOG"',
  'if [ "$1" = metadata ]; then [ -z "$FAKE_METADATA_FAILS" ] || exit 101; cat "$FAKE_METADATA"; exit 0; fi',
  'case " $* " in *" -p ui "*|*" -p app "*) ;; *) exit 0 ;; esac',
  'case "$*" in *runtime_shaders*) exit 0 ;; esac',
  '[ "$FAKE_UNAME" = Darwin ] || exit 0',
  'if ! xcrun -sdk "${SDKROOT:-macosx}" metal -c shaders.metal; then echo "error: failed to run custom build command for \\`gpui_apple v0.2.2\\`"; exit 101; fi',
].join("\n"));
const realGit = spawnSync("sh", ["-c", "command -v git"], { encoding: "utf8" }).stdout.trim();
tool(bin, "git", `unset SDKROOT DEVELOPER_DIR TOOLCHAINS\nexec ${JSON.stringify(realGit)} "$@"`);
tool(bin, "uname", 'if [ "$1" = -s ]; then echo "$FAKE_UNAME"; else exec /usr/bin/uname "$@"; fi');
tool(bin, "xcrun", 'echo "xcrun $*" >> "$FAKE_LOG"\nif [ -n "$FAKE_METAL" ]; then echo "Apple metal version 32023.922"; exit 0; fi\necho \'xcrun: error: unable to find utility "metal", not a developer tool or in PATH\' >&2\nexit 72');

function hostEnv() {
  const env = { ...process.env };
  for (const name of ["CI", "GITHUB_ACTIONS", "GPUI_CHECKS_RUNTIME_SHADERS", "SDKROOT", "CARGO_TARGET_DIR", "CARGO_BUILD_JOBS"]) delete env[name];
  return env;
}

const bashVersion = (shell) => spawnSync(shell, ["-c", 'echo "${BASH_VERSINFO[0]}"'], { encoding: "utf8" }).stdout.trim();
const shells = [];
const pathBash = spawnSync("sh", ["-c", "command -v bash"], { encoding: "utf8" }).stdout.trim();
for (const candidate of ["/bin/bash", "/usr/bin/bash", "/opt/homebrew/bin/bash", "/usr/local/bin/bash", pathBash]) {
  if (!candidate || !existsSync(candidate)) continue;
  const major = bashVersion(candidate);
  if (major && !shells.some((shell) => shell.major === major)) shells.push({ path: candidate, major });
}
const bash = shells[0].path;
const shellsLabel = shells.map((shell) => `bash ${shell.major}`).join(", ");

let runs = 0;
function run(args, { shell = bash, tree = gpuiTree, os = "Darwin", metal = false, env = {} } = {}) {
  const log = join(root, `run-${++runs}.log`);
  writeFileSync(log, "");
  const result = spawnSync(shell, [join(tree, "scripts/build/check-fast.sh"), "--no-fmt", ...args], {
    cwd: tree,
    encoding: "utf8",
    env: { ...hostEnv(), PATH: `${bin}:${process.env.PATH}`, FAKE_LOG: log, FAKE_METADATA: metadataFile, FAKE_UNAME: os, FAKE_METAL: metal ? "1" : "", ...env },
  });
  const calls = readFileSync(log, "utf8").split("\n").filter(Boolean);
  return { ...result, calls, clippy: calls.filter((line) => line.startsWith("cargo clippy")), probes: calls.filter((line) => line.startsWith("xcrun") && line.endsWith(" metal --version")), builds: calls.filter((line) => line.startsWith("xcrun") && line.endsWith(" -c shaders.metal")), metadata: calls.filter((line) => line.startsWith("cargo metadata")) };
}

const plainClippy = "cargo clippy -p theme -p state -p ui -p app --no-deps --all-targets --message-format=short -- -D warnings";
const gpuiClippy = plainClippy.replace(" --no-deps", " -p test-features --no-deps");
const runtimeClippy = "cargo clippy -p theme -p state -p ui -p app -p test-features --features gpui_macos/runtime_shaders,gpui_platform/runtime_shaders --no-deps --all-targets --message-format=short -- -D warnings";
const passed = (result) => {
  assert.equal(result.status, 0, `${result.stdout}\n${result.stderr}`);
  assert.match(result.stdout, /^ok {3}clippy /m);
};

test(`clippy passes on a Mac without a Metal compiler under ${shellsLabel}`, () => {
  for (const { path, major } of shells) {
    const result = run([], { shell: path });
    passed(result);
    assert.deepEqual(result.clippy, [runtimeClippy], `bash ${major}`);
    assert.deepEqual(result.probes, ["xcrun -sdk macosx metal --version"], `bash ${major}`);
    assert.deepEqual(result.builds, [], `bash ${major}`);
    assert.equal(result.metadata.length, 1, `bash ${major}`);
    assert.match(result.stderr, /no Metal compiler \(xcrun metal fails\)/, `bash ${major}`);
  }
});

test("without the fallback the same Mac fails clippy in gpui_apple's build script, which is issue 8086", () => {
  const result = run([], { env: { GPUI_CHECKS_RUNTIME_SHADERS: "0" } });
  assert.equal(result.status, 1);
  assert.deepEqual(result.clippy, [gpuiClippy]);
  assert.match(result.stdout, /^FAIL clippy /m);
  assert.match(result.stdout, /check-fast: failed: clippy/);
  assert.deepEqual(result.probes, []);
  assert.deepEqual(result.builds, ["xcrun -sdk macosx metal -c shaders.metal"]);
});

test("a Mac with a Metal compiler passes no shader feature", () => {
  for (const { path, major } of shells) {
    const result = run([], { shell: path, metal: true });
    passed(result);
    assert.deepEqual(result.clippy, [gpuiClippy], `bash ${major}`);
    assert.deepEqual(result.metadata, [], `bash ${major}`);
    assert.doesNotMatch(result.stderr, /runtime_shaders/, `bash ${major}`);
  }
});

test("crates that never build Metal get no feature even when the Mac has no Metal compiler", () => {
  const result = run([], { tree: plainTree });
  passed(result);
  assert.deepEqual(result.clippy, ["cargo clippy -p theme -p state -p test-features --no-deps --all-targets --message-format=short -- -D warnings"]);
});

test("CI never falls back unless GPUI_CHECKS_RUNTIME_SHADERS=1 asks for it", () => {
  for (const { path, major } of shells) {
    const ci = run([], { shell: path, metal: true, env: { CI: "1" } });
    passed(ci);
    assert.deepEqual(ci.clippy, [plainClippy], `bash ${major}`);
    assert.deepEqual([...ci.probes, ...ci.metadata], [], `bash ${major}`);
    const forced = run([], { shell: path, env: { CI: "1", GPUI_CHECKS_RUNTIME_SHADERS: "1" } });
    passed(forced);
    assert.deepEqual(forced.clippy, [runtimeClippy.replace(" -p test-features", "")], `bash ${major}`);
    assert.deepEqual([...forced.probes, ...forced.builds], [], `bash ${major}`);
  }
  const unforced = run([], { env: { CI: "true" } });
  assert.equal(unforced.status, 1);
  assert.deepEqual(unforced.clippy, [plainClippy]);
});

test("Linux never asks for xcrun and runs the plain clippy", () => {
  const result = run([], { os: "Linux" });
  passed(result);
  assert.deepEqual(result.clippy, [plainClippy]);
  assert.deepEqual([...result.probes, ...result.builds, ...result.metadata], []);
});

test("the probe asks for the SDK the build script compiles with", () => {
  const result = run([], { metal: true, env: { SDKROOT: "/sdk/MacOSX.sdk" } });
  passed(result);
  assert.deepEqual(result.probes, ["xcrun -sdk /sdk/MacOSX.sdk metal --version"]);
});

test("--no-clippy never probes for the Metal compiler", () => {
  const result = run(["--no-clippy"]);
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual([...result.probes, ...result.metadata, ...result.clippy], []);
});

test("a failed cargo metadata fails clippy instead of building without the features", () => {
  const result = run([], { env: { FAKE_METADATA_FAILS: "1" } });
  assert.equal(result.status, 1);
  assert.deepEqual(result.clippy, []);
  assert.match(result.stdout, /^FAIL clippy \(cargo metadata failed\)$/m);
  assert.match(result.stderr, /^check-fast: cargo metadata failed, so the runtime_shaders features for theme state ui app are unknown$/m);
  assert.doesNotMatch(result.stderr, /No such file/);
});

test("check.sh and check-fast.sh share one copy of the probe", () => {
  for (const script of ["check.sh", "build/check-fast.sh"]) {
    const source = readFileSync(join(repo, "scripts", script), "utf8");
    assert.match(source, /^\. "\$\w+\/scripts\/lib\/runtime-shaders\.sh"$/m, script);
    assert.doesNotMatch(source, /xcrun -sdk "|runtime_shaders_needed\(\) \{|set_shader_flags\(\) \{|has_runtime_shaders/, script);
  }
});

test("fmt checks changed and new files whatever their names are, and remembers the ones that failed", () => {
  const names = ["crates/ui/café.rs", "crates/ui/new 日本.rs", 'crates/ui/a"b\\c.rs', "crates/ui/cut.rs\nb.rs"];
  const unchanged = "crates/ui/cut.rs";
  const oneLine = (name) => name.replace("\n", " and ");
  const listed = (list) => list.map(oneLine).sort();
  const fake = join(root, "fmt-bin");
  mkdirSync(fake);
  tool(fake, "cargo", "exit 0");
  tool(fake, "rustfmt", [
    'names=; while [ $# -gt 0 ]; do case "$1" in --edition) shift ;; --) shift; names=1; break ;; esac; shift; done',
    "status=0",
    'one() { head -1 "$1" >> "$FAKE_LOG"; if grep -q broken "$1"; then echo "error: expected item"; status=1; elif grep -q drift "$1"; then printf "Diff in %s:1:\\n" "$2"; status=1; fi; }',
    'if [ -z "$names" ]; then copy=$(mktemp); cat > "$copy"; one "$copy" "<stdin>"; rm "$copy"; exit $status; fi',
    'for file in "$@"; do one "$file" "$PWD/$file"; if grep -q "mod lost" "$file"; then echo "Error writing files: failed to resolve mod lost"; status=1; fi; done',
    "exit $status",
  ].join("\n"));
  const parent = "crates/ui/parent.rs";
  for (const all of [false, true]) {
    for (const { path, major } of shells) {
      const tree = makeTree(`a|b ${all} ${major}`, ["ui"]);
      const git = (...args) => execFileSync("git", ["-C", tree, ...args]);
      git("init", "-q");
      writeFileSync(join(tree, names[0]), "clean\n");
      writeFileSync(join(tree, unchanged), `${unchanged}\n`);
      git("add", "crates");
      git("-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-q", "-m", "first");
      const fill = (name, text, age = 0) => {
        writeFileSync(join(tree, name), `${oneLine(name)}\n${text}\n`);
        const time = Date.now() / 1000 - age;
        utimesSync(join(tree, name), time, time);
      };
      for (const name of names) fill(name, "drift");
      fill(parent, "mod lost;", 60);
      const log = join(root, `fmt-${all}-${major}.log`);
      const check = (args) => {
        writeFileSync(log, "");
        const result = spawnSync(path, [join(tree, "scripts/build/check-fast.sh"), "--no-clippy", ...args], {
          cwd: tree, encoding: "utf8", env: { ...hostEnv(), PATH: `${fake}:${process.env.PATH}`, FAKE_LOG: log },
        });
        return { ...result, files: readFileSync(log, "utf8").split("\n").filter(Boolean).sort() };
      };
      const label = `all files ${all}, bash ${major}`;
      const first = check(all ? ["--all-files"] : []);
      assert.equal(first.status, 1, `${label}: ${first.stdout}${first.stderr}`);
      assert.deepEqual(first.files, listed([...names, parent, ...(all ? [unchanged] : [])]), `${label}: a name with a line break never stands for the file its first line names`);
      assert.doesNotMatch(first.stdout, /failed to resolve/, `${label}: a module of a checked file is never opened through it`);
      const failed = readFileSync(join(tree, "target", "check-fast", "fmt-failed-names"), "utf8").split("\0").filter(Boolean).sort();
      assert.deepEqual(failed, [...names].sort(), label);
      assert.deepEqual(check([]).files, listed(all ? [...names, parent] : names), `${label}: a failed file is checked again`);
      for (const name of names) fill(name, "clean", 60);
      const clean = check(all ? ["--all-files"] : []);
      assert.equal(clean.status, 0, `${label}: ${clean.stdout}${clean.stderr}`);
      assert.match(check([]).stdout, /nothing changed since the last check/, label);
      fill(names[0], "broken");
      for (const time of ["first", "second"]) {
        const broken = check([]);
        assert.equal(broken.status, 1, `${label}: a file rustfmt can't read fails the ${time} time too`);
        assert.deepEqual(broken.files, [names[0]], label);
      }
    }
  }
});

test("after a failed --all-files, the next run checks what cargo fmt named and everything changed since the last check", () => {
  const fake = join(root, "cargo-bin");
  mkdirSync(fake);
  tool(fake, "cargo", 'cat "$FAKE_CARGO"; exit "$FAKE_EXIT"');
  tool(fake, "rustfmt", 'head -1 >> "$FAKE_LOG"');
  for (const { path, major } of shells) {
    const tree = makeTree(`cargo ${major}`, ["ui"]);
    const git = (...args) => execFileSync("git", ["-C", tree, ...args]);
    const [reached, late, outside] = ["reached", "late", "outside"].map((name) => `crates/ui/${name}.rs`);
    const write = (name, age) => {
      writeFileSync(join(tree, name), `${name}\n`);
      utimesSync(join(tree, name), Date.now() / 1000 - age, Date.now() / 1000 - age);
    };
    git("init", "-q");
    write(reached, 600);
    write(outside, 600);
    git("add", "crates");
    git("-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-q", "-m", "first");
    const log = join(root, `cargo-${major}.log`);
    const said = join(root, `cargo-${major}.txt`);
    const check = (args, lines = [], exit = 0) => {
      writeFileSync(log, "");
      writeFileSync(said, lines.map((line) => `${line}\n`).join(""));
      const result = spawnSync(path, [join(tree, "scripts/build/check-fast.sh"), "--no-clippy", ...args], {
        cwd: tree, encoding: "utf8", env: { ...hostEnv(), PATH: `${fake}:${process.env.PATH}`, FAKE_LOG: log, FAKE_CARGO: said, FAKE_EXIT: String(exit) },
      });
      return { ...result, files: readFileSync(log, "utf8").split("\n").filter(Boolean).sort() };
    };
    const opened = (...names) => names.map((name) => `Formatting ${tree}/${name}`);
    const checkedAt = (age) => utimesSync(join(tree, "target", "check-fast", "fmt-stamp"), Date.now() / 1000 - age, Date.now() / 1000 - age);
    assert.match(check([]).stdout, /nothing changed since the last check/);
    checkedAt(300);

    const named = check(["--all-files"], [...opened(reached), `Diff in ${tree}/${reached}:3:`], 1);
    assert.equal(named.status, 1, `bash ${major}: ${named.stdout}${named.stderr}`);
    assert.deepEqual(named.files, [outside], `bash ${major}: cargo fmt already opened the other one`);
    assert.deepEqual(check([]).files, [reached], `bash ${major}: the file cargo fmt named, although it didn't change`);
    assert.match(check([]).stdout, /nothing changed since the last check/, `bash ${major}: it was fine this time`);

    checkedAt(300);
    write(late, 60);
    const unnamed = check(["--all-files"], [...opened(reached, late), "error: this file contains an unclosed delimiter"], 101);
    assert.equal(unnamed.status, 1, `bash ${major}: ${unnamed.stdout}${unnamed.stderr}`);
    assert.deepEqual(unnamed.files, [outside]);
    assert.deepEqual(check([]).files, [late], `bash ${major}: cargo fmt named no file, so what changed since the last good check counts as unchecked`);
  }
});
