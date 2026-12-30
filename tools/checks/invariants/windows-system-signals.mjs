import assert from "node:assert/strict";
import { test } from "node:test";
import { readCode } from "../../../scripts/lib/gpui-source.mjs";
import { maskRust, parseItems } from "../desktop-stubs.mjs";

test("Windows system events cannot fall back to the silent desktop adapters (#18810)", () => {
  for (const path of ["control_signals/platform.rs", "platform/mod.rs"]) {
    const source = readCode(`crates/app/src/${path}`);
    const { stubs } = parseItems(maskRust(source), source);
    const missing = stubs.filter(({ symbol, builds }) =>
      builds.includes("windows") && ["observe", "observe_screen_lock", "seconds_since_input"].includes(symbol));
    assert.deepEqual(missing, [], path);
  }
});

test("the desktop shell keeps both native power subscriptions alive (#18810)", () => {
  const shell = readCode("crates/app/src/shell/mod.rs");
  const signals = readCode("crates/app/src/control_signals/platform.rs");
  assert.match(shell, /control_signals::install\(cx\)/);
  for (const [event, asleep] of [["sleep", true], ["wake", false]]) {
    assert.match(signals, new RegExp(String.raw`on_system_${event}\(\|_\| (?:crate::control_signals::)?note_sleep\(${asleep}\)\)\s*\.detach\(\)`));
  }
});
