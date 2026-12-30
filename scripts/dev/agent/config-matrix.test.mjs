import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const repo = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const configMatrix = join(repo, "scripts/dev/agent", "config-matrix");
const scratch = realpathSync(mkdtempSync(join(tmpdir(), "config-matrix-test-")));
test.after(() => rmSync(scratch, { recursive: true, force: true }));

const bin = join(scratch, "bin");
const home = join(scratch, "home");
mkdirSync(bin, { recursive: true });
mkdirSync(home, { recursive: true });

function tool(directory, name, body) {
  const path = join(directory, name);
  writeFileSync(path, `#!/bin/sh\n${body}\n`);
  chmodSync(path, 0o755);
  return path;
}

const fakeTree = join(scratch, "tree");
mkdirSync(join(fakeTree, "crates", "ui", "src", "tests"), { recursive: true });
mkdirSync(join(fakeTree, "scripts/dev/agent", "config_matrix"), { recursive: true });
writeFileSync(join(fakeTree, "crates", "ui", "src", "tests", "config_matrix_known.json"), "[]\n");
writeFileSync(join(fakeTree, "scripts/dev/agent", "config_matrix", "live.py"), "import sys\n");

const dependency = (name, extra = {}) => ({ name, rename: null, kind: null, target: null, optional: false, ...extra });
const member = (name, features, dependencies) => ({ name, features: Object.fromEntries(features.map((feature) => [feature, []])), dependencies });
const metadataFile = join(scratch, "metadata.json");
writeFileSync(metadataFile, JSON.stringify({
  packages: [
    member("ui", [], [
      dependency("gpui"),
      dependency("gpui_macos", { target: 'cfg(target_os = "macos")' }),
      dependency("gpui_platform", { kind: "dev", target: 'cfg(target_os = "macos")' }),
    ]),
    member("gpui", ["default"], []),
    member("gpui_apple", ["default", "runtime_shaders"], [dependency("gpui")]),
    member("gpui_macos", ["default", "runtime_shaders"], [dependency("gpui"), dependency("gpui_apple")]),
    member("gpui_platform", ["default", "runtime_shaders"], [dependency("gpui"), dependency("gpui_macos")]),
  ],
}));

const testBinary = tool(bin, "ui-test", [
  'echo "test-binary $*" >> "$FAKE_LOG"',
  'echo "running 1 test"',
  'echo "test $1 ... ok"',
  'echo "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3102 filtered out; finished in 0.01s"',
].join("\n"));

const cargo = tool(bin, "fake-cargo", [
  'echo "cargo $*" >> "$FAKE_LOG"',
  'if [ "$1" = metadata ]; then [ -z "$FAKE_METADATA_FAILS" ] || exit 101; cat "$FAKE_METADATA"; exit 0; fi',
  'case "$*" in',
  '  *runtime_shaders*) ;;',
  '  *) if [ "$FAKE_UNAME" = Darwin ] && ! xcrun -sdk "${SDKROOT:-macosx}" metal -c shaders.metal; then echo "error: failed to run custom build command for \\`gpui_apple v0.2.2\\`" >&2; exit 101; fi ;;',
  'esac',
  `case " $* " in *" --no-run "*) echo '{"reason":"compiler-artifact","profile":{"test":true},"target":{"name":"ui"},"executable":"${testBinary}"}'; exit 0 ;; esac`,
  '[ -z "$FAKE_TEST_OUTPUT" ] || cat "$FAKE_TEST_OUTPUT"',
  'exit "${FAKE_TEST_EXIT:-0}"',
].join("\n"));
const realGit = spawnSync("sh", ["-c", "command -v git"], { encoding: "utf8" }).stdout.trim();
tool(bin, "git", `unset SDKROOT DEVELOPER_DIR TOOLCHAINS\nexec ${JSON.stringify(realGit)} "$@"`);
tool(bin, "uname", 'if [ "$1" = -s ]; then echo "$FAKE_UNAME"; else exec /usr/bin/uname "$@"; fi');
tool(bin, "xcrun", [
  'echo "xcrun $*" >> "$FAKE_LOG"',
  'if [ -n "$FAKE_METAL" ]; then case " $* " in *" --version "*) echo "Apple metal version 32023.922" ;; esac; exit 0; fi',
  'echo \'xcrun: error: unable to find utility "metal", not a developer tool or in PATH\' >&2',
  "exit 72",
].join("\n"));
for (const name of ["rsync", "ssh"]) tool(bin, name, `echo "${name} $*" >> "$FAKE_LOG"\nexit 97`);
tool(bin, "timeout", 'shift\nexec "$@"');

function hostEnv() {
  const env = { ...process.env };
  for (const name of ["CI", "GITHUB_ACTIONS", "GPUI_CHECKS_RUNTIME_SHADERS", "SDKROOT", "CARGO", "CARGO_TARGET_DIR", "RUSTC_WRAPPER"]) delete env[name];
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

const PART = "tests::config_matrix::the_fast_matrix_matches_its_baseline_for_inner_folds_in_the_sidebar";
const OTHER = "tests::config_matrix::the_fast_matrix_matches_its_baseline_for_keys_in_the_top_strip";

const nocapturePassing = [
  "running 2 tests",
  `test ${PART} ... MATRIX fast InnerFolds sidebar: 6 cases, 1 finding(s)`,
  "MATRIX\tfold inner group, active tab inside\trows rebuilt\tlayout=sidebar sidebar=docked\t40 rows",
  "ok",
  `test ${OTHER} ... MATRIX fast Keys top: 9 cases, 0 finding(s)`,
  "ok",
  "",
  "test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 3101 filtered out; finished in 41.20s",
].join("\n");

let runs = 0;
function run(args = [], { shell = bash, os = "Darwin", metal = false, output = nocapturePassing, exitCode = 0, env = {} } = {}) {
  const id = ++runs;
  const log = join(scratch, `run-${id}.log`);
  const outputFile = join(scratch, `run-${id}.out`);
  writeFileSync(log, "");
  writeFileSync(outputFile, `${output}\n`);
  const out = join(scratch, `out-${id}`);
  const result = spawnSync(shell, [configMatrix, "--out", out, ...args], {
    encoding: "utf8",
    env: {
      ...hostEnv(),
      HOME: home,
      PATH: `${bin}:${process.env.PATH}`,
      CARGO: cargo,
      FAKE_LOG: log,
      FAKE_METADATA: metadataFile,
      FAKE_UNAME: os,
      FAKE_METAL: metal ? "1" : "",
      FAKE_TEST_OUTPUT: outputFile,
      FAKE_TEST_EXIT: String(exitCode),
      ...env,
    },
  });
  const calls = readFileSync(log, "utf8").split("\n").filter(Boolean);
  return {
    ...result,
    out,
    calls,
    tests: calls.filter((line) => line.startsWith("cargo test")),
    metadata: calls.filter((line) => line.startsWith("cargo metadata")),
    probes: calls.filter((line) => line.startsWith("xcrun") && line.endsWith(" metal --version")),
    builds: calls.filter((line) => line.startsWith("xcrun") && line.endsWith(" -c shaders.metal")),
    network: calls.filter((line) => /^(rsync|ssh) /.test(line)),
  };
}

const runtimeFeatures = "--features gpui_macos/runtime_shaders,gpui_platform/runtime_shaders";
const fastTest = "cargo test -p ui --lib config_matrix -- --test-threads 1 --nocapture";
const runtimeFastTest = `cargo test -p ui --lib ${runtimeFeatures} config_matrix -- --test-threads 1 --nocapture`;
const fullBuild = "cargo test -p ui --lib --no-run --message-format=json";
const runtimeFullBuild = `cargo test -p ui --lib ${runtimeFeatures} --no-run --message-format=json`;
const geometryDump = "cargo test -p ui --lib tests::config_matrix::dump_live_command_bar_geometry -- --ignored --exact";
const runtimeGeometryDump = `cargo test -p ui --lib ${runtimeFeatures} tests::config_matrix::dump_live_command_bar_geometry -- --ignored --exact`;
const liveArgs = ["--live", "--tree", fakeTree, "--old", "/Applications/Old.app", "--new", "/Applications/New.app"];
const fullArgs = ["--full", "--tree", fakeTree, "--shards", "1"];

test("a passing fast run passes even though --nocapture prints ok on its own line", () => {
  const result = run([], { metal: true });
  assert.equal(result.status, 0, result.stderr);
});

test("a fast run whose cargo test fails fails, even when an earlier part printed ok", () => {
  const failing = [
    "running 2 tests",
    `test ${PART} ... MATRIX fast InnerFolds sidebar: 6 cases, 1 finding(s)`,
    "ok",
    `test ${OTHER} ... MATRIX fast Keys top: 9 cases, 1 finding(s)`,
    "FAILED",
    "",
    "test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 3101 filtered out; finished in 41.20s",
  ].join("\n");
  const result = run([], { metal: true, output: failing, exitCode: 101 });
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /the fast matrix failed with exit 101/);
});

test("a fast run where no fast part ran fails", () => {
  const nothing = [
    "running 1 test",
    "test tests::config_matrix::the_axes_are_the_settings_both_apps_declare ... ok",
    "",
    "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3102 filtered out; finished in 0.01s",
  ].join("\n");
  const result = run([], { metal: true, output: nothing });
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /no fast matrix part ran/);
});

test("an ignored fast part beside a passing helper test fails", () => {
  const ignored = [
    "running 2 tests",
    `test ${PART} ... ignored`,
    "test tests::config_matrix::the_axes_are_the_settings_both_apps_declare ... ok",
    "",
    "test result: ok. 1 passed; 0 failed; 1 ignored; 0 measured; 3101 filtered out; finished in 0.02s",
  ].join("\n");
  const result = run([], { metal: true, output: ignored });
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /no fast matrix part ran/);
});

test(`the fast run passes on a Mac without a Metal compiler under ${shellsLabel}`, () => {
  for (const { path, major } of shells) {
    const result = run([], { shell: path });
    assert.equal(result.status, 0, `bash ${major}\n${result.stdout}\n${result.stderr}`);
    assert.deepEqual(result.tests, [runtimeFastTest], `bash ${major}`);
    assert.deepEqual(result.probes, ["xcrun -sdk macosx metal --version"], `bash ${major}`);
    assert.deepEqual(result.builds, [], `bash ${major}`);
    assert.equal(result.metadata.length, 1, `bash ${major}`);
    assert.match(result.stderr, /no Metal compiler \(xcrun metal fails\)/, `bash ${major}`);
  }
});

test("without the fallback the same Mac fails the fast run in gpui_apple's build script, which is issue 8131", () => {
  const result = run([], { env: { GPUI_CHECKS_RUNTIME_SHADERS: "0" } });
  assert.notEqual(result.status, 0);
  assert.deepEqual(result.tests, [fastTest]);
  assert.deepEqual(result.builds, ["xcrun -sdk macosx metal -c shaders.metal"]);
  assert.match(readFileSync(join(result.out, "log.txt"), "utf8"), /unable to find utility "metal"[\s\S]*failed to run custom build command for `gpui_apple/);
  assert.match(result.stderr, /the fast subset matched no test/);
});

test(`--full builds its test binary with the fallback and runs every shard under ${shellsLabel}`, () => {
  for (const { path, major } of shells) {
    const result = run(fullArgs, { shell: path });
    assert.equal(result.status, 0, `bash ${major}\n${result.stdout}\n${result.stderr}`);
    assert.deepEqual(result.tests, [runtimeFullBuild], `bash ${major}`);
    assert.deepEqual(result.builds, [], `bash ${major}`);
    assert.equal(result.calls.filter((line) => line.startsWith("test-binary ")).length, 2, `bash ${major}`);
  }
});

test("--full without the fallback never finds a test binary on that Mac", () => {
  const result = run(fullArgs, { env: { GPUI_CHECKS_RUNTIME_SHADERS: "0" } });
  assert.notEqual(result.status, 0);
  assert.deepEqual(result.tests, [fullBuild]);
  assert.deepEqual(result.builds, ["xcrun -sdk macosx metal -c shaders.metal"]);
  assert.deepEqual(result.calls.filter((line) => line.startsWith("test-binary ")), []);
});

test(`--live dumps its geometry with the fallback under ${shellsLabel}`, () => {
  for (const { path, major } of shells) {
    const result = run(liveArgs, { shell: path, output: "test result: ok. 1 passed; 0 failed; 0 ignored" });
    assert.deepEqual(result.tests, [runtimeGeometryDump], `bash ${major}`);
    assert.deepEqual(result.builds, [], `bash ${major}`);
    assert.equal(result.status, 1, `bash ${major}`);
    assert.match(result.stderr, /the geometry dump wrote no .*geometry\.json/, `bash ${major}`);
    assert.deepEqual(result.network, [], `bash ${major}`);
  }
});

test("--live without the fallback fails the geometry dump on that Mac", () => {
  const result = run(liveArgs, { env: { GPUI_CHECKS_RUNTIME_SHADERS: "0" } });
  assert.equal(result.status, 1);
  assert.deepEqual(result.tests, [geometryDump]);
  assert.match(result.stderr, /the command-bar geometry dump failed/);
  assert.deepEqual(result.network, []);
});

test("a Mac with a Metal compiler runs exactly the cargo tests it ran before", () => {
  for (const { path, major } of shells) {
    const fast = run([], { shell: path, metal: true });
    assert.equal(fast.status, 0, `bash ${major}\n${fast.stderr}`);
    assert.deepEqual(fast.tests, [fastTest], `bash ${major}`);
    assert.deepEqual(fast.metadata, [], `bash ${major}`);
    assert.doesNotMatch(fast.stderr, /runtime_shaders/, `bash ${major}`);
    const full = run(fullArgs, { shell: path, metal: true });
    assert.equal(full.status, 0, `bash ${major}\n${full.stderr}`);
    assert.deepEqual(full.tests, [fullBuild], `bash ${major}`);
    const live = run(liveArgs, { shell: path, metal: true, output: "test result: ok. 1 passed; 0 failed; 0 ignored" });
    assert.deepEqual(live.tests, [geometryDump], `bash ${major}`);
  }
});

test("CI never falls back unless GPUI_CHECKS_RUNTIME_SHADERS=1 asks for it", () => {
  for (const { path, major } of shells) {
    const ci = run([], { shell: path, metal: true, env: { CI: "1" } });
    assert.equal(ci.status, 0, `bash ${major}\n${ci.stderr}`);
    assert.deepEqual(ci.tests, [fastTest], `bash ${major}`);
    assert.deepEqual([...ci.probes, ...ci.metadata], [], `bash ${major}`);
    const forced = run([], { shell: path, env: { CI: "1", GPUI_CHECKS_RUNTIME_SHADERS: "1" } });
    assert.equal(forced.status, 0, `bash ${major}\n${forced.stderr}`);
    assert.deepEqual(forced.tests, [runtimeFastTest], `bash ${major}`);
    assert.deepEqual([...forced.probes, ...forced.builds], [], `bash ${major}`);
  }
  const unforced = run([], { env: { CI: "true" } });
  assert.notEqual(unforced.status, 0);
  assert.deepEqual(unforced.tests, [fastTest]);
  assert.deepEqual(unforced.probes, []);
});

test("Linux never asks for xcrun and runs the plain cargo test", () => {
  const result = run([], { os: "Linux" });
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(result.tests, [fastTest]);
  assert.deepEqual([...result.probes, ...result.builds, ...result.metadata], []);
});

test("the probe asks for the SDK the build script compiles with", () => {
  const result = run([], { metal: true, env: { SDKROOT: "/sdk/MacOSX.sdk" } });
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(result.probes, ["xcrun -sdk /sdk/MacOSX.sdk metal --version"]);
});

test("a failed cargo metadata stops the run instead of testing without the features", () => {
  for (const args of [[], fullArgs, liveArgs]) {
    const result = run(args, { env: { FAKE_METADATA_FAILS: "1" } });
    assert.notEqual(result.status, 0, args.join(" "));
    assert.deepEqual(result.tests, [], args.join(" "));
    assert.match(result.stderr, /^config-matrix: cargo metadata failed, so the runtime_shaders features for ui are unknown$/m, args.join(" "));
    assert.deepEqual(result.network, [], args.join(" "));
  }
});

test("--help still prints the usage without probing for Metal", () => {
  const result = run(["--help"]);
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /GPUI_CHECKS_RUNTIME_SHADERS=1\|0 forces it on or off/);
  assert.deepEqual(result.calls, []);
});

test("config-matrix shares the one probe in scripts/lib/runtime-shaders.sh", () => {
  const source = readFileSync(configMatrix, "utf8");
  assert.match(source, /^\. "\$tree\/scripts\/lib\/runtime-shaders\.sh"$/m);
  assert.doesNotMatch(source, /xcrun -sdk "|runtime_shaders_needed\(\) \{|set_shader_flags\(\) \{|has_runtime_shaders/);
  const cargoTests = source.match(/"\$\{CARGO:-cargo\}" test -p ui[^\n]*/g);
  assert.equal(cargoTests.length, 3);
  for (const call of cargoTests) assert.match(call, /\$\{shader_flags\[@\]\+"\$\{shader_flags\[@\]\}"\}/, call);
});
