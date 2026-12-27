import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import adapters from "../tools/lint-rules/adapter-traits.cjs";
import splitBaselines from "../tools/lint-rules/split-baselines.cjs";

const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const TRAIT = "crates/demo/src/shell.rs::Shell";
const FULL = "pub trait Shell {\n    const WORDS: [&'static str; 2];\n    fn install(&self);\n}\n";
const LAZY = 'pub trait Shell {\n    const WORDS: [&\'static str; 2] = ["{", ";"];\n    const PLAIN: bool;\n    fn install(&self) {}\n    fn sized(&self, _: [u8; 2]) -> bool {\n        if self.on() { true } else { false }\n    }\n    fn needed(&self);\n}\n';
const impls = (...files) => Object.fromEntries(files.map((file) => [`crates/demo/src/shell/${file}`, "impl super::Shell for Native {}\n"]));

function check(files, list = { named: {}, defaults: {} }) {
  const root = mkdtempSync(join(tmpdir(), "os-adapters-"));
  try {
    const all = { "tools/lint-rules/adapter-traits.json": JSON.stringify(list), ...files };
    for (const [path, text] of Object.entries(all)) {
      mkdirSync(dirname(join(root, path)), { recursive: true });
      writeFileSync(join(root, path), text);
    }
    return adapters.check(root).errors;
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

const about = (errors) => errors.map((error) => error.match(/gives (\w+) a default|names \S+?::(\w+),|lists \S+ (\w+),/)?.slice(1).find(Boolean));

test("a trait that two OS files implement may not have default methods or constants", () => {
  const files = { "crates/demo/src/shell.rs": LAZY, ...impls("macos.rs", "windows/mod.rs") };
  assert.deepEqual(about(check(files)), ["WORDS", "install", "sized"]);
  assert.deepEqual(check({ ...files, "crates/demo/src/shell.rs": FULL }), []);
});

test("a trait with one OS file or only test doubles is left alone, unless it is named", () => {
  const files = { "crates/demo/src/shell.rs": LAZY, ...impls("macos.rs", "shared.rs", "fake.rs", "linux_tests.rs", "tests/windows.rs") };
  assert.deepEqual(check(files), []);
  assert.deepEqual(about(check(files, { named: { [TRAIT]: "hands every call on" }, defaults: {} })), ["WORDS", "install", "sized"]);
});

test("a constant that starts with a block is a default too", () => {
  const trait = "pub trait Shell {\n    const READY: bool = { true };\n    const fn count() -> u8 { 1 }\n    const PLAIN: bool;\n    fn needed(&self);\n}\n";
  assert.deepEqual(about(check({ "crates/demo/src/shell.rs": trait, ...impls("macos.rs", "windows.rs") })), ["READY", "count"]);
});

test("a constant inside a default method hides neither the next default nor the next required method", () => {
  const trait = (next) => `pub trait Shell {\n    fn held(&self) { const LOCAL: u8 = 1; }\n    fn closure(&self) { const PICK: fn() -> u8 = || { 1 }; }\n    ${next}\n}\n`;
  const defaults = { [TRAIT]: ["closure", "held"] };
  const errors = (next) => check({ "crates/demo/src/shell.rs": trait(next), ...impls("macos.rs", "windows.rs") }, { named: {}, defaults });
  assert.deepEqual(about(errors("fn newly_added(&self) {}")), ["newly_added"]);
  assert.deepEqual(errors("fn needed(&self);"), []);
  assert.deepEqual(errors("fn sized<const N: usize>(&self) -> impl Iterator<Item = u8>;"), []);
  assert.deepEqual(about(errors("fn sized<const N: usize>(&self) -> impl Iterator<Item = u8> { [0; N].into_iter() }\n    fn after(&self) {}")), ["after", "sized"]);
});

test("an implementation counts only for the trait of that name in the crate it uses", () => {
  const files = {
    "crates/demo-shell/src/lib.rs": LAZY,
    "crates/other/src/shell.rs": LAZY,
    "crates/app/src/shell/macos.rs": "impl demo_shell::Shell for Native {}\n",
    "crates/app/src/shell/windows.rs": "use demo_shell::Shell;\nimpl Shell for Native {}\n",
  };
  const errors = check(files);
  assert.deepEqual(about(errors), ["WORDS", "install", "sized"]);
  assert.ok(errors.every((error) => error.startsWith("crates/demo-shell/")), errors.join("\n"));
  const unclear = Object.fromEntries(Object.entries(files).map(([path, text]) => [path, path.startsWith("crates/app/") ? "impl Shell for Native {}\n" : text]));
  assert.equal(check(unclear).length, 6);
});

test("the list only shrinks: an entry that matches nothing fails", () => {
  const files = { "crates/demo/src/shell.rs": LAZY, ...impls("macos.rs", "linux.rs") };
  const defaults = { [TRAIT]: ["WORDS", "install", "sized"] };
  assert.deepEqual(check(files, { named: {}, defaults }), []);
  assert.deepEqual(about(check({ ...files, "crates/demo/src/shell.rs": FULL }, { named: {}, defaults })), ["WORDS", "install", "sized"]);
  assert.deepEqual(about(check(files, { named: { "crates/demo/src/gone.rs::Gone": "x" }, defaults })), ["Gone"]);
});

test("the repository's known adapter traits are found and its list is exact", () => {
  assert.deepEqual(adapters.check(repoRoot).errors, []);
  const found = [...adapters.adapterTraits(repoRoot).keys()].map((key) => key.split("::")[1]);
  for (const name of ["ShellBackend", "PopupHostBridge", "DesktopUpdateDriver"]) assert.ok(found.includes(name), name);
});

test("every held OS switch says whether it needs the OS or could be shared today", () => {
  const rows = [...splitBaselines.readRatchet(repoRoot)].filter(([spot]) => spot.startsWith("os-split-outside-adapter "));
  assert.ok(rows.length > 0);
  assert.deepEqual(rows.filter(([, { reason }]) => !/^(?:native|history): \S/.test(reason)), []);
});
