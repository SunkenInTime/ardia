import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { cfgHolds, checkDesktopStubs, readBaselines, readUmbrellas, scanDesktopStubs, umbrellaErrors } from "./desktop-stubs.mjs";
import { collectUnmetNeeds, readMatrix } from "./parity-check.mjs";

const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..", "..");

function inTree(files, look) {
  const root = mkdtempSync(join(tmpdir(), "desktop-stubs-"));
  try {
    for (const [path, text] of Object.entries(files)) {
      mkdirSync(dirname(join(root, path)), { recursive: true });
      writeFileSync(join(root, path), text);
    }
    return look(root);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

const found = (files) =>
  inTree(files, (root) => {
    const { modules, unresolved } = scanDesktopStubs(root);
    assert.deepEqual(unresolved, []);
    return [...modules.values()].flatMap(({ source, stubs }) => [...stubs.keys()].map((symbol) => `${source.replace("crates/demo/src/", "")} ${symbol}`));
  });

const STUB = "pub fn share() -> bool {\n    false\n}\n";
const REAL = "pub fn share() -> bool {\n    ask_the_system()\n}\n";

test("a stub counts by what each OS builds, whatever its file is called", () => {
  const ways = {
    "a path attribute": '#[cfg_attr(target_os = "macos", path = "mac.rs")]\n#[cfg_attr(not(target_os = "macos"), path = "native.rs")]\nmod share;\n',
    "two gated modules": '#[cfg(target_os = "macos")]\n#[path = "mac.rs"]\nmod share;\n#[cfg(not(target_os = "macos"))]\n#[path = "native.rs"]\nmod share;\n',
    "an OS family": '#[cfg(target_os = "macos")]\n#[path = "mac.rs"]\nmod share;\n#[cfg(any(windows, all(unix, not(target_vendor = "apple"))))]\n#[path = "native.rs"]\nmod share;\n',
    "an inline module": '#[cfg(not(target_os = "macos"))]\nmod share {\n    #[path = "../native.rs"]\n    mod native;\n}\n',
    "an include": '#[cfg(not(target_os = "macos"))]\nmod share {\n    include!("native.rs");\n}\n',
  };
  for (const [name, lib] of Object.entries(ways)) {
    assert.deepEqual(found({ "crates/demo/src/lib.rs": lib, "crates/demo/src/mac.rs": REAL, "crates/demo/src/native.rs": STUB }), ["native.rs share"], name);
  }
});

test("a stub inside a shared file counts, and so does one that only Windows builds", () => {
  const lib = `#[cfg(unix)]\n${REAL}#[cfg(not(unix))]\n${STUB}#[cfg(windows)]\nmod only {\n    pub fn inner() {}\n}\n`;
  assert.deepEqual(found({ "crates/demo/src/lib.rs": lib }), ["lib.rs share", "lib.rs only::inner"]);
});

test("an OS is held back only by the stubs it builds itself", () => {
  const lib = `#[cfg(windows)]\npub fn only_windows() {}\n#[cfg(not(target_os = "macos"))]\npub fn both() {}\n`;
  const { linux, windows } = inTree({ "crates/demo/src/lib.rs": lib }, (root) =>
    collectUnmetNeeds({ unsupportedOps: { linux: {}, windows: {} }, stubModules: scanDesktopStubs(root).modules }));
  assert.deepEqual([...linux], ["stub:demo.lib#both"]);
  assert.deepEqual([...windows], ["stub:demo.lib#only_windows", "stub:demo.lib#both"]);
});

test("code that macOS builds too, tests and unbuilt files are not stubs", () => {
  const lib = `${STUB}#[cfg(target_os = "macos")]\npub fn mac() {}\n#[cfg(all(test, windows))]\npub fn checked() {}\n#[cfg(all(unix, target_os = "macos"))]\nmod deep;\n`;
  assert.deepEqual(found({ "crates/demo/src/lib.rs": lib, "crates/demo/src/deep.rs": STUB, "crates/demo/src/platform.rs": STUB }), []);
});

test("a quote character before a module hides neither its path nor its OS", () => {
  for (const quote of ["'\"'", "b'\"'", "'\\''", "'\\\"'"]) {
    const lib = `fn quoted(ch: char) -> bool {\n    ch == ${quote}\n}\n#[cfg(windows)]\n#[path = "share/native.rs"]\nmod os;\n`;
    assert.deepEqual(found({ "crates/demo/src/lib.rs": lib, "crates/demo/src/share/native.rs": STUB }), ["share/native.rs share"], quote);
  }
});

test("a file that excludes an OS at its top is not built there", () => {
  const lib = "mod shared;\n";
  const shared = (gate) => found({ "crates/demo/src/lib.rs": lib, "crates/demo/src/shared.rs": `#![cfg(${gate})]\n${STUB}` });
  assert.deepEqual(shared('not(target_os = "macos")'), ["shared.rs share"]);
  assert.deepEqual(shared('target_os = "macos"'), []);
});

test("cfg conditions are read per OS, and an unknown flag settles nothing", () => {
  const on = (condition) => ["macos", "linux", "windows"].map((os) => cfgHolds(condition, os));
  assert.deepEqual(on("not(any(windows, target_os = \"macos\"))"), [false, true, false]);
  assert.deepEqual(on('all(unix, target_family = "unix")'), [true, true, false]);
  assert.deepEqual(on('all(feature = "x", windows)'), [false, false, null]);
  assert.deepEqual(on('any(feature = "x", windows)'), [null, null, true]);
  assert.deepEqual(on('not(feature = "x")'), [null, null, null]);
});

test("an umbrella issue is no reason, whether it is listed or found by how many modules share it", () => {
  const files = {
    "crates/demo/src/lib.rs": `#[cfg(windows)]\n${STUB}`,
    "spec/desktop-stubs/demo.lib.json": '{"source": "crates/demo/src/lib.rs", "stubs": {"share": "tracked:#5077"}}\n',
  };
  const errors = (umbrellas) => inTree({ ...files, "scripts/umbrella-issues.json": umbrellas }, (root) => checkDesktopStubs(root).errors);
  assert.deepEqual(errors("{}"), []);
  assert.match(errors('{"5077": "the port"}').join("\n"), /demo\.lib\.json share points at #5077, which covers the port/);

  const sharing = (count) => new Map(Array.from({ length: count }, (_, at) => [`demo.m${at}`, { stubs: { share: "tracked:#9" } }]));
  assert.deepEqual(umbrellaErrors(sharing(6), {}), []);
  assert.match(umbrellaErrors(sharing(7), {})[0], /#9 tracks stubs in 7 modules/);
});

test("the repository lists its umbrella issues, and no stub points at one", () => {
  const umbrellas = readUmbrellas(repoRoot);
  assert.ok(Object.hasOwn(umbrellas, "5077"));
  assert.ok(Object.hasOwn(umbrellas, String(readMatrix(repoRoot).trackingIssue)));
  assert.deepEqual(umbrellaErrors(readBaselines(repoRoot), umbrellas), []);
});
