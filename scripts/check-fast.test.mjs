import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";

const repo = join(dirname(fileURLToPath(import.meta.url)), "..");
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
  mkdirSync(join(tree, "scripts", "lib"), { recursive: true });
  copyFileSync(join(repo, "scripts", "check-fast.sh"), join(tree, "scripts", "check-fast.sh"));
  copyFileSync(join(repo, "scripts", "lib", "runtime-shaders.sh"), join(tree, "scripts", "lib", "runtime-shaders.sh"));
  tool(join(tree, "scripts"), "lint-patterns.sh", 'echo "patterns: 0 findings"');
  writeFileSync(join(tree, "scripts", "lint-render-reach.mjs"), 'console.log("reach: 0 findings");\n');
  for (const crate of crates) mkdirSync(join(tree, "crates", crate), { recursive: true });
  return tree;
}

const gpuiTree = makeTree("gpui", ["ardia-theme", "ardia-state", "ardia-ui", "ardia-app"]);
const plainTree = makeTree("plain", ["ardia-theme", "ardia-state"]);

const dependency = (name, extra = {}) => ({ name, rename: null, kind: null, target: null, optional: false, ...extra });
const member = (name, features, dependencies) => ({ name, features: Object.fromEntries(features.map((feature) => [feature, []])), dependencies });
const metadataFile = join(root, "metadata.json");
writeFileSync(metadataFile, JSON.stringify({
  packages: [
    member("ardia-state", ["test-hooks"], []),
    member("ardia-theme", ["test-hooks"], []),
    member("ardia-ui", [], [
      dependency("gpui"),
      dependency("gpui_macos", { target: 'cfg(target_os = "macos")' }),
      dependency("gpui_platform", { kind: "dev", target: 'cfg(target_os = "macos")' }),
    ]),
    member("ardia-app", [], [dependency("ardia-ui"), dependency("gpui_platform"), dependency("gpui_macos", { target: 'cfg(target_os = "macos")' })]),
    member("gpui", ["default"], []),
    member("gpui_apple", ["default", "runtime_shaders"], [dependency("gpui")]),
    member("gpui_macos", ["default", "runtime_shaders"], [dependency("gpui"), dependency("gpui_apple")]),
    member("gpui_platform", ["default", "runtime_shaders"], [dependency("gpui"), dependency("gpui_macos")]),
  ],
}));

tool(bin, "cargo", [
  'echo "cargo $*" >> "$FAKE_LOG"',
  'if [ "$1" = metadata ]; then [ -z "$FAKE_METADATA_FAILS" ] || exit 101; cat "$FAKE_METADATA"; exit 0; fi',
  'case " $* " in *" -p ardia-ui "*|*" -p ardia-app "*) ;; *) exit 0 ;; esac',
  'case "$*" in *runtime_shaders*) exit 0 ;; esac',
  '[ "$FAKE_UNAME" = Darwin ] || exit 0',
  'if ! xcrun -sdk "${SDKROOT:-macosx}" metal -c shaders.metal; then echo "error: failed to run custom build command for \\`gpui_apple v0.2.2\\`"; exit 101; fi',
].join("\n"));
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
  const result = spawnSync(shell, [join(tree, "scripts", "check-fast.sh"), "--no-fmt", ...args], {
    cwd: tree,
    encoding: "utf8",
    env: { ...hostEnv(), PATH: `${bin}:${process.env.PATH}`, FAKE_LOG: log, FAKE_METADATA: metadataFile, FAKE_UNAME: os, FAKE_METAL: metal ? "1" : "", ...env },
  });
  const calls = readFileSync(log, "utf8").split("\n").filter(Boolean);
  return { ...result, calls, clippy: calls.filter((line) => line.startsWith("cargo clippy")), probes: calls.filter((line) => line.startsWith("xcrun") && line.endsWith(" metal --version")), builds: calls.filter((line) => line.startsWith("xcrun") && line.endsWith(" -c shaders.metal")), metadata: calls.filter((line) => line.startsWith("cargo metadata")) };
}

const plainClippy = "cargo clippy -p ardia-theme -p ardia-state -p ardia-ui -p ardia-app --no-deps --all-targets --message-format=short -- -D warnings";
const gpuiClippy = plainClippy.replace(" --no-deps", " -p ardia-test-features --no-deps");
const runtimeClippy = "cargo clippy -p ardia-theme -p ardia-state -p ardia-ui -p ardia-app -p ardia-test-features --features gpui_macos/runtime_shaders,gpui_platform/runtime_shaders --no-deps --all-targets --message-format=short -- -D warnings";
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
  assert.deepEqual(result.clippy, ["cargo clippy -p ardia-theme -p ardia-state -p ardia-test-features --no-deps --all-targets --message-format=short -- -D warnings"]);
});

test("CI never falls back unless GPUI_CHECKS_RUNTIME_SHADERS=1 asks for it", () => {
  for (const { path, major } of shells) {
    const ci = run([], { shell: path, metal: true, env: { CI: "1" } });
    passed(ci);
    assert.deepEqual(ci.clippy, [plainClippy], `bash ${major}`);
    assert.deepEqual([...ci.probes, ...ci.metadata], [], `bash ${major}`);
    const forced = run([], { shell: path, env: { CI: "1", GPUI_CHECKS_RUNTIME_SHADERS: "1" } });
    passed(forced);
    assert.deepEqual(forced.clippy, [runtimeClippy.replace(" -p ardia-test-features", "")], `bash ${major}`);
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
  assert.match(result.stderr, /^check-fast: cargo metadata failed, so the runtime_shaders features for ardia-theme ardia-state ardia-ui ardia-app are unknown$/m);
  assert.doesNotMatch(result.stderr, /No such file/);
});

test("gpui-checks.sh and check-fast.sh share one copy of the probe", () => {
  for (const script of ["gpui-checks.sh", "check-fast.sh"]) {
    const source = readFileSync(join(repo, "scripts", script), "utf8");
    assert.match(source, /^\. "\$\w+\/scripts\/lib\/runtime-shaders\.sh"$/m, script);
    assert.doesNotMatch(source, /xcrun -sdk "|runtime_shaders_needed\(\) \{|set_shader_flags\(\) \{|has_runtime_shaders/, script);
  }
});
