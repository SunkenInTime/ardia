import assert from "node:assert/strict";
import { test } from "node:test";
import { readCode } from "../../../scripts/lib/gpui-source.mjs";

test("tab drag pointers and targets share desktop coordinates across displays (#17125)", () => {
  for (const file of ["drag", "tab_strip", "drag/cross_window", "strip_drag/screen_rect"]) {
    const source = readCode(`crates/ui/src/sidebar/${file}.rs`);
    assert.doesNotMatch(source, /\b(?:w|win|window)\.bounds\(\)(?!\.size\b)/, file);
  }
  const mac = readCode("third_party/gpui/gpui_macos/src/window.rs");
  const windows = readCode("third_party/gpui/gpui_windows/src/window.rs");
  assert.match(mac, /fn cross_window_bounds\(&self\)[^{]+\{[^}]*\.desktop\b/);
  assert.match(windows, /fn cross_window_bounds\(&self\)[^{]+\{[^}]*\.scale_factor\(\)/);
});
