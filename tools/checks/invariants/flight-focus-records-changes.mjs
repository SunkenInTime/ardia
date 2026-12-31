import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

test("the flight recorder keeps focus changes, not every pump's unchanged focus", () => {
  const body = functionBody(production(read("crates/profile/src/expect.rs")), "ardia_focused");
  assert.match(body, /let changed = WATCHDOG\.lock\(\)\.follow_focus\(window\);/);
  assert.match(body, /if changed \{\s*record_flight\(EventKind::FocusChange,[^;]*\);\s*\}/);
});
