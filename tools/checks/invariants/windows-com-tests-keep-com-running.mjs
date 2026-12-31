import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { readCode, root } from "../../../scripts/lib/gpui-source.mjs";

const SOURCES = "third_party/gpui/gpui_windows/src";
const STARTS = /\b(?:CoInitializeEx|OleInitialize|OleApartment::new)\s*\(/g;
const KEEPS = /keep_factories_loaded\(\);\s*(?:unsafe\s*\{\s*|let \w+ = (?:\w+::)*)$/;

const TEST_MODULE = /#\[cfg\((?:test\b|all\(test\b)[^\]]*\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{/;
const TEST_FILE = /(?:^|[\\/])(?:\w+_)?tests?(?:\.rs|[\\/])/;

const unkept = (code, name = "") => {
  const start = TEST_FILE.test(name) ? 0 : code.search(TEST_MODULE);
  if (start < 0) return 0;
  const body = code.slice(start);
  return [...body.matchAll(STARTS)].filter(({ index }) => !KEEPS.test(body.slice(0, index))).length;
};

test("Windows tests keep COM running before they start it, so one test can't stop it under another", () => {
  const files = readdirSync(join(root, SOURCES), { recursive: true }).filter((name) => name.endsWith(".rs"));
  const started = files.filter((name) => readCode(`${SOURCES}/${name}`).search(STARTS) >= 0);
  assert.ok(started.length >= 3, "the check still finds the tests that start COM");
  assert.deepEqual(files.filter((name) => unkept(readCode(`${SOURCES}/${name}`), name) > 0), []);
});

test("the check tells a kept start from a bare one, whatever the test module is called", () => {
  const bare = "fn a() { unsafe { OleInitialize(None).unwrap() }; }";
  const kept = "fn a() { crate::fast::winrt_factory::keep_factories_loaded(); unsafe { CoInitializeEx(None, X) }; }";
  for (const module of ["#[cfg(test)] mod tests", "#[cfg(test)]\nmod native_tests", "#[cfg(all(test, windows))] pub(crate) mod com"]) {
    assert.equal(unkept(`${module} { ${bare} }`), 1, module);
    assert.equal(unkept(`${module} { ${kept} }`), 0, module);
  }
  const guarded = "let _ole = crate::util::OleApartment::new().unwrap();";
  assert.equal(unkept(`#[cfg(test)] mod tests { fn a() { ${guarded} } }`), 1);
  assert.equal(unkept(`#[cfg(test)] mod tests { fn a() { crate::fast::winrt_factory::keep_factories_loaded(); ${guarded} } }`), 0);
  assert.equal(unkept(bare), 0);
  for (const name of ["fast/shell_tests.rs", "fast\\shell_tests.rs"]) assert.equal(unkept(bare, name), 1, name);
});
