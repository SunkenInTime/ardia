import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import "./lib/scratch-git.mjs";

const repo = join(dirname(fileURLToPath(import.meta.url)), "..");
const root = realpathSync(mkdtempSync(join(tmpdir(), "check-shaders-")));
test.after(() => rmSync(root, { recursive: true, force: true }));

const tree = join(root, "tree");
const bin = join(root, "bin");
mkdirSync(join(tree, "scripts/build"), { recursive: true });
mkdirSync(join(tree, "tools/checks"), { recursive: true });
mkdirSync(join(tree, "scripts", "lib"), { recursive: true });
mkdirSync(join(tree, "scripts/dev/agent"), { recursive: true });
mkdirSync(bin, { recursive: true });
mkdirSync(join(tree, "scripts", "ci"), { recursive: true });
mkdirSync(join(tree, "crates", "app"), { recursive: true });
copyFileSync(join(repo, "scripts", "ci", "test-runner.py"), join(tree, "scripts", "ci", "test-runner.py"));
copyFileSync(join(repo, "scripts/check.sh"), join(tree, "scripts/check.sh"));
copyFileSync(join(repo, "scripts", "lib", "current-copy.sh"), join(tree, "scripts", "lib", "current-copy.sh"));
copyFileSync(join(repo, "scripts", "lib", "runtime-shaders.sh"), join(tree, "scripts", "lib", "runtime-shaders.sh"));
copyFileSync(join(repo, "scripts", "lib", "rust-format.sh"), join(tree, "scripts", "lib", "rust-format.sh"));
copyFileSync(join(repo, "scripts/dev/agent", "deadline"), join(tree, "scripts/dev/agent", "deadline"));
chmodSync(join(tree, "scripts/check.sh"), 0o755);
chmodSync(join(tree, "scripts/dev/agent", "deadline"), 0o755);
execFileSync("git", ["init", "-q", tree]);

const dependency = (name, extra = {}) => ({ name, rename: null, kind: null, target: null, optional: false, ...extra });
const member = (name, features, dependencies, tests = []) => ({
  name,
  features: Object.fromEntries(features.map((feature) => [feature, []])),
  dependencies,
  targets: [{ name: name.replaceAll("-", "_"), kind: ["lib"] }, ...tests.map((test) => ({ name: test, kind: ["test"] }))],
});
const metadata = {
  packages: [
    member("import-readers", ["test-hooks"], [dependency("fs"), dependency("state"), dependency("theme")]),
    member("fs", ["test-hooks"], []),
    member("platform", ["test-hooks"], []),
    member("sync", ["test-hooks"], [dependency("fs"), dependency("state"), dependency("theme")]),
    member("webkit", ["test-hooks"], [dependency("state"), dependency("engine"), dependency("telemetry"), dependency("profile"), dependency("import-readers", { target: 'cfg(target_os = "macos")' })]),
    member("state", ["test-hooks"], []),
    member("theme", ["test-hooks"], []),
    member("shell", [], [dependency("gpui"), dependency("gpui", { kind: "dev" })]),
    member("ui", [], [
      dependency("shell"),
      dependency("gpui"),
      dependency("gpui_macos", { target: 'cfg(target_os = "macos")' }),
      dependency("gpui_platform", { kind: "dev", target: 'cfg(target_os = "macos")' }),
    ], ["shots", "integration"]),
    member("app", ["attached-harness"], [
      dependency("import-readers"),
      dependency("fs"),
      dependency("sync"),
      dependency("webkit"),
      dependency("ui"),
      dependency("gpui_platform"),
      dependency("gpui_macos", { target: 'cfg(target_os = "macos")' }),
    ]),
    member("app-host", [], [dependency("app"), dependency("gpui_platform")]),
    member("renamed-host", [], [dependency("gpui_macos", { rename: "mac_backend" })]),
    member("gpui", ["default", "font-kit"], [dependency("gpui_platform", { kind: "dev" })]),
    member("gpui_apple", ["default", "runtime_shaders"], [dependency("gpui")]),
    member("gpui_macos", ["default", "runtime_shaders"], [dependency("gpui"), dependency("gpui_apple", { target: 'cfg(target_os = "macos")' })]),
    member("gpui_platform", ["default", "runtime_shaders", "x11"], [dependency("gpui"), dependency("gpui_macos", { target: 'cfg(target_os = "macos")' })], ["attached_linux", "attached_macos", "attached_windows"]),
    member("test-features", ["focused-windows"], [], ["focused_attached_windows"]),
    member("gpui_linux", ["default"], [dependency("gpui", { target: 'cfg(target_os = "linux")' })]),
  ],
};
const metadataFile = join(root, "metadata.json");
writeFileSync(metadataFile, JSON.stringify(metadata));

function tool(name, body) {
  writeFileSync(join(bin, name), `#!/bin/sh\n${body}\n`);
  chmodSync(join(bin, name), 0o755);
}
tool("cargo", 'echo "cargo $*" >> "$FAKE_LOG"\nif [ -n "$ARDIA_GOLDENS" ]; then echo "pictures $ARDIA_GOLDENS $ARDIA_GOLDENS_OUT $FONTCONFIG_FILE for $*" >> "$FAKE_LOG"; fi\nif [ "$1" = metadata ]; then [ -z "$FAKE_METADATA_FAILS" ] || exit 101; cat "$FAKE_METADATA"; fi\nif [ "$1" = test ] && [ -n "$FAKE_BUILD" ]; then cat "$FAKE_BUILD"; fi\nif [ "$1" = fmt ]; then [ -z "$FAKE_FORMATTED" ] || cat "$FAKE_FORMATTED"; exit "${FAKE_FMT_EXIT:-0}"; fi\nexit 0');
tool("rustfmt", 'echo "rustfmt $*" >> "$FAKE_LOG"\nif grep -q drift; then echo "Diff in <stdin>:1:"; fi\nexit 0');
const realGit = spawnSync("sh", ["-c", "command -v git"], { encoding: "utf8" }).stdout.trim();
tool("git", `unset SDKROOT DEVELOPER_DIR TOOLCHAINS\nexec ${JSON.stringify(realGit)} "$@"`);
tool("uname", 'if [ "$1" = -s ]; then echo "$FAKE_UNAME"; else exec /usr/bin/uname "$@"; fi');
tool("xvfb-run", 'echo "display $GPUI_ATTACHED_REQUIRE_DISPLAY $*" >> "$FAKE_LOG"\nshift 3\nexec "$@"');
tool("xcrun", 'echo "xcrun $*" >> "$FAKE_LOG"\nif [ -n "$FAKE_METAL" ]; then echo "Apple metal version 32023.922"; exit 0; fi\necho \'xcrun: error: unable to find utility "metal", not a developer tool or in PATH\' >&2\nexit 72');

function hostEnv() {
  const env = { ...process.env };
  for (const name of ["CI", "AGENT_NONCE", "NODE_TEST_CONTEXT", "GPUI_CHECKS_RUNTIME_SHADERS", "GPUI_CHECKS_CI", "GPUI_CHECKS_OUT", "ARDIA_REQUIRE_TRANSLATE_SHIM", "GITHUB_ACTIONS", "SDKROOT", "ARDIA_GOLDENS", "ARDIA_GOLDENS_OUT", "ARDIA_SHOTS", "FONTCONFIG_FILE"]) delete env[name];
  return env;
}

let runs = 0;
function run(args, { os = "Darwin", metal = false, env = {}, at = tree } = {}) {
  const log = join(root, `run-${++runs}.log`);
  writeFileSync(log, "");
  const build = join(root, `build-${runs}.json`);
  const crates = args[1]?.split(",") ?? [];
  const tests = metadata.packages.filter((pkg) => crates.includes(pkg.name)).flatMap((pkg) => pkg.targets)
    .filter((target) => target.kind.includes("test") && target.name !== "focused_attached_windows" && (target.name !== "attached_linux" || os === "Linux"));
  writeFileSync(build, tests.map((target) => JSON.stringify({ target, executable: join(bin, target.name) })).join("\n"));
  const result = spawnSync(join(at, "scripts/check.sh"), args, {
    cwd: at,
    encoding: "utf8",
    env: {
      ...hostEnv(),
      PATH: `${bin}:${process.env.PATH}`,
      GPUI_CHECKS_HERE: "1",
      FAKE_LOG: log,
      FAKE_BUILD: build,
      FAKE_METADATA: metadataFile,
      FAKE_UNAME: os,
      FAKE_METAL: metal ? "1" : "",
      ...env,
    },
  });
  const calls = readFileSync(log, "utf8").split("\n").filter(Boolean);
  return { ...result, calls, cargo: calls.filter((line) => line.startsWith("cargo ") && !line.startsWith("cargo metadata")) };
}

const featuresOf = (line) => (line.match(/--features (\S+)/) || [])[1]?.split(",") ?? [];
const onlyCall = (result, prefix) => {
  assert.equal(result.status, 0, result.stderr);
  const lines = result.cargo.filter((line) => line.startsWith(prefix));
  assert.equal(lines.length, 1, result.calls.join("\n"));
  return lines[0];
};

test("a Mac without a Metal compiler builds Metal crates with gpui_macos runtime shaders", () => {
  for (const crate of ["ui", "app", "gpui_macos", "gpui_platform"]) {
    const result = run(["--crates", crate, "clippy"]);
    const line = onlyCall(result, "cargo clippy");
    assert.ok(featuresOf(line).includes("gpui_macos/runtime_shaders"), line);
    assert.match(line, new RegExp(`-p ${crate} -p test-features --features \\S+ --all-targets -- -D warnings$`));
    assert.match(result.stderr, /no Metal compiler \(xcrun metal fails\)/);
  }
  const workspace = onlyCall(run(["check"]), "cargo check");
  assert.equal(workspace, "cargo check --locked --workspace --all-targets --features gpui_apple/runtime_shaders,gpui_macos/runtime_shaders,gpui_platform/runtime_shaders,mac_backend/runtime_shaders");
  const all = onlyCall(run(["clippy"]), "cargo clippy");
  assert.match(all, /-p import-readers\b/);
  assert.match(all, /-p fs\b/);
  assert.match(all, /-p platform\b/);
  assert.match(all, /-p sync\b/);
  assert.match(all, /-p webkit\b/);
  assert.deepEqual(featuresOf(all), ["gpui_macos/runtime_shaders", "gpui_platform/runtime_shaders"]);
});

test("a Metal crate reached only through gpui_platform or a renamed dependency gets a feature its own manifest names", () => {
  assert.deepEqual(featuresOf(onlyCall(run(["--crates", "app-host", "clippy"]), "cargo clippy")), ["gpui_platform/runtime_shaders"]);
  assert.deepEqual(featuresOf(onlyCall(run(["--crates", "gpui", "clippy"]), "cargo clippy")), ["gpui_platform/runtime_shaders"]);
  assert.deepEqual(featuresOf(onlyCall(run(["--crates", "gpui_apple", "clippy"]), "cargo clippy")), ["gpui_apple/runtime_shaders"]);
  assert.deepEqual(featuresOf(onlyCall(run(["--crates", "renamed-host", "clippy"]), "cargo clippy")), ["mac_backend/runtime_shaders"]);
});

test("a Mac without a Metal compiler passes no feature to crates that never build Metal", () => {
  for (const crates of ["import-readers", "fs", "platform", "sync", "webkit", "state", "theme", "shell", "gpui_linux", "state,theme"]) {
    const line = onlyCall(run(["--crates", crates, "clippy"]), "cargo clippy");
    assert.doesNotMatch(line, /--features/, crates);
  }
  const mixed = onlyCall(run(["--crates", "state,ui", "clippy"]), "cargo clippy");
  assert.match(mixed, /^cargo clippy --locked --no-deps -p state -p ui -p test-features --features gpui_macos\/runtime_shaders,gpui_platform\/runtime_shaders --all-targets/);
});

test("the test step builds and runs with the same runtime shader features", () => {
  const result = run(["--crates", "ui", "test"]);
  assert.equal(result.status, 0, result.stderr);
  const tests = result.cargo.filter((line) => line.startsWith("cargo test"));
  assert.ok(tests.length >= 3, result.calls.join("\n"));
  for (const line of tests) assert.match(line, /-p ui -p test-features --features gpui_macos\/runtime_shaders,gpui_platform\/runtime_shaders( |$)/, line);
  assert.ok(tests.some((line) => line.endsWith(" --bins --test integration --test shots")), "a glob would also pick test-features' own tests");
  for (const other of [{ os: "Linux" }, { env: { CI: "1", RUNNER_TEMP: root } }]) {
    const lines = run(["--crates", "ui", "test"], other).cargo;
    assert.ok(lines.some((line) => line.endsWith(" -p ui --bins --test integration --test shots")), lines.join("\n"));
  }
  const state = run(["--crates", "state", "test"]);
  assert.equal(state.status, 0, state.stderr);
  for (const line of state.cargo.filter((entry) => entry.startsWith("cargo test"))) assert.doesNotMatch(line, /--features/, line);
});

test("gpui_platform runs only the host's attached test and supplies Linux with x11 and a display (#19255)", () => {
  for (const [os, target] of [["Linux", "attached_linux"], ["Darwin", "attached_macos"], ["MINGW64_NT", "attached_windows"]]) {
    for (const env of [{}, { CI: "1" }]) {
      const result = run(["--crates", "gpui_platform", "test"], { os, env });
      const log = result.calls.join("\n");
      assert.equal(result.status, 0, log + result.stderr);
      assert.deepEqual(result.cargo.flatMap((line) => [...line.matchAll(/--test (\S+)/g)].map((match) => match[1])), [target], log);
      for (const line of result.cargo) assert.equal(line.includes("--features gpui_platform/x11"), os === "Linux", line);
      const displays = result.calls.filter((line) => line.startsWith("display "));
      assert.equal(displays.length, os === "Linux" ? 1 : 0, log);
      if (os === "Linux") assert.match(displays[0], /^display 1 -a -s -screen 0 1280x1024x24 -noreset cargo test .*--test attached_linux/);
    }
  }
});

test("a mixed selection keeps the built UI tests and leaves out the gated focused Windows harness", () => {
  const result = run(["--crates", "ui,test-features", "test"], { os: "MINGW64_NT" });
  assert.equal(result.status, 0, result.stderr);
  assert.ok(result.cargo.some((line) => line.endsWith("--bins --test integration --test shots")), result.calls.join("\n"));
  assert.doesNotMatch(result.cargo.join("\n"), /focused_attached_windows|--test \*/);
});

test("the test step compares ui's reference images in CI, where the shots harness refuses to draw nothing (#16503)", () => {
  const pictures = (result) => {
    assert.equal(result.status, 0, result.stderr);
    return result.calls.filter((line) => line.startsWith("pictures "));
  };
  const env = { CI: "true", RUNNER_TEMP: root };
  for (const os of ["Linux", "Darwin"]) {
    const result = run(["--crates", "ui", "test"], { os, metal: true, env });
    const compared = pictures(result);
    assert.equal(compared.length, 1, result.calls.join("\n"));
    assert.ok(compared[0].startsWith(`pictures check ${root}/ui-goldens ${tree}/third_party/gpui/gpui_linux/src/linux/test-fonts.conf for test `), compared[0]);
    assert.match(compared[0], /--no-fail-fast .*--bins/);
    for (const line of result.cargo.filter((entry) => entry.startsWith("cargo test"))) assert.equal(line.includes("--features gpui_platform/x11"), os === "Linux", line);
  }
  assert.deepEqual(pictures(run(["--crates", "ui", "test"], { os: "Linux" })), [], "outside CI the harness prints its hint and passes");
  assert.deepEqual(pictures(run(["--crates", "state", "test"], { os: "Linux", env })), []);
  assert.ok(pictures(run(["--crates", "ui", "test"], { os: "Linux", env: { ...env, ARDIA_GOLDENS: "update" } })).every((line) => line.startsWith("pictures update ")), "a chosen mode is kept");
});

test("the macOS app test group runs the built dispatcher once per case and keeps the other targets", () => {
  tool("macos_harnesses", 'test "$PWD" = "$CARGO_MANIFEST_DIR" || exit 1\necho "dispatch $*" >> "$FAKE_LOG"');
  const build = join(root, "build.json");
  writeFileSync(build, ["integration", "macos_harnesses", "refusal_dialog_attached"].map((name) =>
    JSON.stringify({ target: { name, kind: ["test"] }, executable: join(bin, name) })).join("\n"));
  const result = run(["--crates", "app", "test"], { env: { FAKE_BUILD: build } });
  assert.equal(result.status, 0, result.stderr + result.stdout);
  assert.ok(result.cargo.some((line) => line.endsWith("--bins --test integration --test refusal_dialog_attached")));
  const calls = result.calls.filter((line) => line.startsWith("dispatch "));
  assert.equal(new Set(calls).size, 11);
  assert.equal(calls.length, 11);
  assert.ok(calls.includes("dispatch quit_question_attached"));
});

test("the macOS attached and dialogs harnesses get the features too", () => {
  assert.equal(onlyCall(run(["attached"]), "cargo test"), "cargo test --locked -p gpui_platform -p test-features --features gpui_macos/runtime_shaders,gpui_platform/runtime_shaders --test attached_macos");
  assert.equal(onlyCall(run(["dialogs"]), "cargo test"), "cargo test --locked -p app -p test-features --features gpui_macos/runtime_shaders,gpui_platform/runtime_shaders --test macos_harnesses -- quit_question_attached");
});

test("a Mac with a Metal compiler passes no shader feature", () => {
  const expected = {
    "--crates ui clippy": "cargo clippy --locked --no-deps -p ui -p test-features --all-targets -- -D warnings",
    check: "cargo check --locked --workspace --all-targets",
    attached: "cargo test --locked -p gpui_platform -p test-features --test attached_macos",
    dialogs: "cargo test --locked -p app -p test-features --test macos_harnesses -- quit_question_attached",
  };
  for (const [args, command] of Object.entries(expected)) {
    const result = run(args.split(" "), { metal: true });
    assert.deepEqual(result.cargo, [command], args);
    assert.deepEqual(result.calls.filter((line) => line.startsWith("cargo metadata")), [], args);
    assert.deepEqual(result.calls.filter((line) => line.startsWith("xcrun")), ["xcrun -sdk macosx metal --version"], args);
    assert.doesNotMatch(result.stderr, /runtime_shaders/, args);
  }
  const tests = run(["--crates", "ui", "test"], { metal: true });
  assert.equal(tests.status, 0, tests.stderr);
  for (const line of tests.cargo.filter((entry) => entry.startsWith("cargo test"))) assert.doesNotMatch(line, /--features/, line);
});

test("on a Mac outside CI every step that builds a few crates shares the workspace's features", () => {
  for (const args of [["--crates", "ui", "clippy"], ["--crates", "ui", "test"], ["--crates", "app,test-features", "clippy", "attached", "dialogs"], ["clippy"], ["attached"], ["dialogs"]]) {
    const { status, stderr, cargo } = run(args, { metal: true });
    assert.equal(status, 0, stderr);
    assert.ok(cargo.length > 0, args.join(" "));
    for (const line of cargo) assert.match(line, / -p test-features( |$)/, args.join(" "));
  }
  for (const args of [["--crates", "ui", "clippy", "test"], ["attached"], ["dialogs"]]) {
    for (const line of run(args, { metal: true, env: { CI: "1", RUNNER_TEMP: root } }).cargo) assert.doesNotMatch(line, /test-features/, line);
  }
});

test("every target of test-features needs a feature, so selecting it compiles no crate above the one that changed", () => {
  const folder = join(repo, "crates", "test-features");
  const targets = readFileSync(join(folder, "Cargo.toml"), "utf8").split(/^(?=\[)/m).filter((table) => /^\[\[(example|test|bench|bin)\]\]/.test(table));
  const named = targets.map((table) => /^name = "([^"]+)"$/m.exec(table)?.[1]);
  for (const table of targets) assert.match(table, /^required-features = \["[\w-]+"/m, table);
  for (const kind of ["examples", "tests", "benches", "src"]) {
    const files = existsSync(join(folder, kind)) ? readdirSync(join(folder, kind)).map((file) => file.replace(/\.rs$/, "")) : [];
    assert.deepEqual(files.filter((file) => !named.includes(file)), [], `Cargo.toml must name each file of ${kind}/ with required-features`);
  }
});

test("Linux never asks for xcrun and passes no extra feature", () => {
  for (const args of [["--crates", "ui", "clippy"], ["check"], ["--crates", "app", "test"]]) {
    const result = run(args, { os: "Linux" });
    assert.equal(result.status, 0, result.stderr);
    assert.deepEqual(result.calls.filter((line) => line.startsWith("xcrun")), [], args.join(" "));
    for (const line of result.cargo) assert.doesNotMatch(line, /--features/, line);
  }
  assert.equal(onlyCall(run(["--crates", "ui", "clippy"], { os: "Linux" }), "cargo clippy"), "cargo clippy --locked --no-deps -p ui --all-targets -- -D warnings");
});

test("CI never falls back, so it keeps proving the precompiled shaders", () => {
  const result = run(["--crates", "ui", "clippy"], { env: { CI: "1" } });
  assert.equal(onlyCall(result, "cargo clippy"), "cargo clippy --locked --no-deps -p ui --all-targets -- -D warnings");
  assert.deepEqual(result.calls.filter((line) => line.startsWith("xcrun") || line.startsWith("cargo metadata")), []);
  const forced = run(["--crates", "ui", "clippy"], { env: { CI: "1", GPUI_CHECKS_RUNTIME_SHADERS: "1" } });
  assert.deepEqual(featuresOf(onlyCall(forced, "cargo clippy")), ["gpui_macos/runtime_shaders", "gpui_platform/runtime_shaders"]);
});

test("the probe asks for the SDK the build script compiles with", () => {
  const result = run(["--crates", "ui", "clippy"], { metal: true, env: { SDKROOT: "/sdk/MacOSX.sdk" } });
  assert.deepEqual(result.calls.filter((line) => line.startsWith("xcrun")), ["xcrun -sdk /sdk/MacOSX.sdk metal --version"]);
});

test("steps that compile nothing never probe for the Metal compiler", () => {
  const result = run(["fmt"]);
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(result.calls.filter((line) => line.startsWith("xcrun") || line.startsWith("cargo metadata")), []);
});

test("fmt checks every workspace member and every Rust file cargo fmt can't reach, whatever crates are selected", () => {
  const reached = join(tree, "crates", "app", "reached.rs");
  const outside = join(tree, "third_party", "outside", "lib.rs");
  const separate = join(tree, "plugins", "pdf-viewer", "engine", "lib.rs");
  const formatted = join(root, "formatted.txt");
  for (const file of [reached, outside, separate]) mkdirSync(dirname(file), { recursive: true });
  writeFileSync(formatted, `Using rustfmt config file ${tree}/rustfmt.toml\nFormatting ${tree}/crates/other/../app/reached.rs\nSpent 0.001 secs in the parsing phase\n`);
  writeFileSync(reached, "drift\n");
  writeFileSync(separate, "drift\n");
  try {
    for (const [text, exit, status] of [["clean\n", "0", 0], ["drift\n", "0", 1], ["clean\n", "1", 1]]) {
      writeFileSync(outside, text);
      const result = run(["--crates", "ui", "fmt"], { env: { FAKE_FORMATTED: formatted, FAKE_FMT_EXIT: exit } });
      const label = `${JSON.stringify(text)}, cargo fmt exit ${exit}: ${result.stdout}${result.stderr}`;
      assert.equal(result.status, status, label);
      assert.deepEqual(result.cargo, ["cargo fmt --check -- --verbose"], "no crate list can leave a member out");
      assert.deepEqual(result.calls.filter((line) => line.startsWith("rustfmt")), ["rustfmt --edition 2015 --check"], "only the file cargo fmt didn't open is left");
      assert.equal(result.stdout.includes(`Diff in ${outside}:1:`), text === "drift\n", label);
      assert.doesNotMatch(result.stdout, /^(Formatting|Spent|Using)/m);
    }
  } finally {
    for (const file of [reached, outside, separate]) rmSync(file, { force: true });
  }
});

test("fmt works in a checkout whose path holds characters sed would read as syntax", () => {
  for (const name of ["a|b", "a&b [c].*", "a\\1/é"]) {
    const at = join(root, "odd", name);
    cpSync(tree, at, { recursive: true });
    const formatted = join(root, "formatted-odd.txt");
    writeFileSync(formatted, `Formatting ${at}/crates/app/reached.rs\n`);
    writeFileSync(join(at, "crates", "app", "reached.rs"), "drift\n");
    for (const [text, status] of [["clean\n", 0], ["drift\n", 1]]) {
      writeFileSync(join(at, "outside.rs"), text);
      const result = run(["fmt"], { at, env: { FAKE_FORMATTED: formatted } });
      const label = `${name}: ${result.stdout}${result.stderr}`;
      assert.equal(result.status, status, label);
      assert.deepEqual(result.calls.filter((line) => line.startsWith("rustfmt")), ["rustfmt --edition 2015 --check"], label);
      assert.equal(result.stdout.includes(`Diff in ${at}/outside.rs:1:`), status === 1, label);
    }
  }
});

test("fmt reads file names as data, checks files a sparse checkout left out, and skips only the vendored PDF engine under plugins", () => {
  const git = (...args) => execFileSync("git", ["-C", tree, ...args]);
  const names = ["-dash.rs", "third_party/é.rs", "third_party/a|e id;&.rs", "plugins/other/lib.rs", "apps/left-out.rs"];
  const engine = "plugins/pdf-viewer/engine/lib.rs";
  for (const name of [...names, engine]) {
    mkdirSync(dirname(join(tree, name)), { recursive: true });
    writeFileSync(join(tree, name), "drift\n");
  }
  try {
    git("add", "--", "apps/left-out.rs", "plugins/other/lib.rs");
    git("update-index", "--skip-worktree", "apps/left-out.rs");
    rmSync(join(tree, "apps/left-out.rs"));
    const drifted = run(["fmt"]);
    assert.equal(drifted.status, 1, drifted.stderr);
    assert.deepEqual(drifted.stdout.split("\n").filter((line) => line.startsWith("Diff in ")).sort(), names.map((name) => `Diff in ${tree}/${name}:1:`).sort());
    git("rm", "-q", "--sparse", "--cached", "--", "apps/left-out.rs");
    rmSync(join(tree, "plugins/other/lib.rs"));
    for (const name of names.slice(0, 3)) writeFileSync(join(tree, name), "clean\n");
    const clean = run(["fmt"]);
    assert.equal(clean.status, 0, `a deleted file is skipped: ${clean.stdout}${clean.stderr}`);
  } finally {
    git("rm", "-q", "-r", "--sparse", "--cached", "--ignore-unmatch", "--", "apps", "plugins");
    for (const name of ["-dash.rs", "third_party", "apps", "plugins"]) rmSync(join(tree, name), { recursive: true, force: true });
  }
});

test("GPUI_CHECKS_RUNTIME_SHADERS overrides the probe either way", () => {
  const off = run(["--crates", "ui", "clippy"], { env: { GPUI_CHECKS_RUNTIME_SHADERS: "0" } });
  assert.equal(onlyCall(off, "cargo clippy"), "cargo clippy --locked --no-deps -p ui -p test-features --all-targets -- -D warnings");
  assert.deepEqual(off.calls.filter((line) => line.startsWith("xcrun")), []);
  const on = run(["--crates", "ui", "clippy"], { os: "Linux", metal: true, env: { GPUI_CHECKS_RUNTIME_SHADERS: "1" } });
  assert.deepEqual(featuresOf(onlyCall(on, "cargo clippy")), ["gpui_macos/runtime_shaders", "gpui_platform/runtime_shaders"]);
});

test("a failed cargo metadata stops the run instead of building without the features", () => {
  const result = run(["--crates", "ui", "clippy"], { env: { FAKE_METADATA_FAILS: "1" } });
  assert.equal(result.status, 1);
  assert.match(result.stderr, /cargo metadata failed, so the runtime_shaders features for ui are unknown/);
  assert.deepEqual(result.cargo, []);
});

const realCargo = spawnSync("cargo", ["metadata", "--locked", "--offline", "--format-version", "1"], { cwd: repo, encoding: "utf8", maxBuffer: 1 << 28, env: { ...hostEnv(), RUSTUP_AUTO_INSTALL: "0" }, timeout: 60_000, killSignal: "SIGKILL" });
const offlineWorkspace = realCargo.status === 0 ? false : "needs cargo and this workspace's dependencies already fetched";

test("every flag the real workspace gets is one Cargo accepts, and it turns runtime_shaders on wherever gpui_apple builds", { skip: offlineWorkspace }, () => {
  const realBin = join(root, "real-bin");
  mkdirSync(realBin, { recursive: true });
  const cargo = execFileSync("sh", ["-c", "command -v cargo"], { encoding: "utf8" }).trim();
  writeFileSync(join(realBin, "cargo"), `#!/bin/sh\nif [ "$1" = metadata ]; then exec "${cargo}" "$@" --offline --manifest-path "${join(repo, "Cargo.toml")}"; fi\necho "cargo $*" >> "$FAKE_LOG"\n`);
  chmodSync(join(realBin, "cargo"), 0o755);
  for (const crate of ["app", "app-host", "ui", "import-readers", "fs", "platform", "sync", "webkit", "state", "theme", "shell", "gpui", "gpui_macos", "gpui_platform", "gpui_apple"]) {
    const log = join(root, `real-${crate}.log`);
    writeFileSync(log, "");
    const result = spawnSync(join(tree, "scripts/check.sh"), ["--crates", crate, "clippy"], {
      cwd: tree,
      encoding: "utf8",
      env: { ...hostEnv(), PATH: `${realBin}:${bin}:${process.env.PATH}`, GPUI_CHECKS_HERE: "1", GPUI_CHECKS_RUNTIME_SHADERS: "1", FAKE_LOG: log },
    });
    assert.equal(result.status, 0, result.stderr);
    const line = readFileSync(log, "utf8").trim();
    const features = featuresOf(line);
    const resolved = spawnSync(cargo, ["tree", "--locked", "--offline", "--target", "aarch64-apple-darwin", "-e", "normal,build,dev", "-p", crate, "-i", "gpui_apple", "-f", "{p} {f}", ...(features.length ? ["--features", features.join(",")] : [])], { cwd: repo, encoding: "utf8", env: hostEnv() });
    if (features.length === 0) {
      assert.match(resolved.stderr, /did not match any packages/, `${crate}: ${resolved.stderr}`);
    } else {
      assert.equal(resolved.status, 0, `${crate} ${features}: ${resolved.stderr}`);
      assert.match(resolved.stdout.split("\n")[0], /^gpui_apple .*\bruntime_shaders\b/, crate);
    }
  }
});


test("lint starts with the size rule for agents, leaves it to the pull request's own checks in CI, and names a test that exists", () => {
  const name = /^structure_rule="\^(.+)\$"$/m.exec(readFileSync(join(repo, "scripts/check.sh"), "utf8"))[1];
  assert.ok(readFileSync(join(repo, "tools/checks/invariants.test.mjs"), "utf8").includes(`\ntest("${name}", `), "a pattern that matches no test passes without checking anything");
  assert.match(readFileSync(join(repo, "tools/checks/invariants.test.mjs"), "utf8"), /const crateRustPaths = [^;]*existsSync\(join\(root, path\)\)[^;]*;/, "lint runs before a commit, when a deleted file can still be in the index");
  const files = {
    "invariants.test.mjs": `import { test } from "node:test";\nimport { appendFileSync } from "node:fs";\ntest("${name}", () => { appendFileSync(process.env.FAKE_LOG, "size-rule\\n"); if (process.env.FAKE_TOO_BIG) throw new Error("crates/a.rs 603 exceeds 600"); });\ntest("another rule", () => { throw new Error("lint runs only the size rule"); });\n`,
    "lint-patterns.sh": '#!/bin/sh\necho "lint-patterns $*" >> "$FAKE_LOG"\n',
    "lint-render-reach.mjs": "",
  };
  for (const [file, text] of Object.entries(files)) writeFileSync(join(tree, "tools/checks", file), text, { mode: 0o755 });
  try {
    for (const [env, status, calls] of [
      [{}, 0, ["size-rule", "lint-patterns --test"]],
      [{ FAKE_TOO_BIG: "1" }, 1, ["size-rule"]],
      [{ FAKE_TOO_BIG: "1", CI: "true", AGENT_NONCE: "n" }, 1, ["size-rule"]],
      [{ FAKE_TOO_BIG: "1", CI: "true" }, 0, ["lint-patterns --test"]],
    ]) {
      const result = run(["lint"], { os: "Linux", env });
      assert.equal(result.status, status, `${JSON.stringify(env)}: ${result.stdout}${result.stderr}`);
      assert.deepEqual(calls.filter((call) => !result.calls.includes(call)), [], JSON.stringify(env));
      assert.equal(result.calls.includes("lint-patterns --test"), status === 0, JSON.stringify(env));
      if (status) assert.match(`${result.stdout}${result.stderr}`, /crates\/a\.rs 603 exceeds 600/);
    }
  } finally {
    for (const file of Object.keys(files)) rmSync(join(tree, "tools/checks", file), { force: true });
  }
});

test("the lint step fails when the pattern lint or the render reach check fails, so CI can't pass over their errors (#13067)", () => {
  const patterns = join(tree, "tools/checks/lint-patterns.sh");
  const reach = join(tree, "tools/checks/lint-render-reach.mjs");
  const invariants = join(tree, "tools/checks/invariants.test.mjs");
  writeFileSync(invariants, "");
  writeFileSync(patterns, '#!/bin/sh\necho "lint-patterns $*" >> "$FAKE_LOG"\nexit "${FAKE_PATTERNS_EXIT:-0}"\n');
  chmodSync(patterns, 0o755);
  writeFileSync(reach, 'import { appendFileSync } from "node:fs";\nappendFileSync(process.env.FAKE_LOG, "render-reach\\n");\nprocess.exit(Number(process.env.FAKE_REACH_EXIT || 0));\n');
  try {
    for (const [patternsExit, reachExit, ok] of [["0", "0", true], ["1", "0", false], ["0", "1", false], ["2", "0", false]]) {
      const result = run(["lint"], { os: "Linux", env: { FAKE_PATTERNS_EXIT: patternsExit, FAKE_REACH_EXIT: reachExit } });
      const label = `lint-patterns exit ${patternsExit}, render reach exit ${reachExit}`;
      assert.ok(result.calls.includes("lint-patterns --test"), `${label}: ${result.calls}`);
      assert.equal(result.status === 0, ok, `${label}: check exited ${result.status}\n${result.stderr}`);
    }
  } finally {
    for (const file of [patterns, reach, invariants]) rmSync(file, { force: true });
  }
});
