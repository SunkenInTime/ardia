import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, production, read, ui } from "../../../scripts/lib/gpui-source.mjs";

test("Little Ardia and its search choose their display in one place, and every platform says where the pointer is", () => {
  const little = functionBody(production(read(`${ui}/lib.rs`)), "open_little_ardia_window");
  const search = functionBody(production(read(`${ui}/little_search.rs`)), "options");
  for (const [name, body] of [["Little Ardia", little], ["its search", search]]) {
    assert.match(body, /\bOpeningDisplay::choose\(/, `${name} asks window::opening_display`);
    assert.match(body, /\bdisplay\.place\(&mut options\)/, `${name} takes the chosen display`);
  }
  assert.match(production(read(`${app}/shell/mod.rs`)), /from_link: crate::little_handoff::opened_by_link\(&window\),/);
  const gpui = "third_party/gpui";
  for (const path of ["gpui_windows/src/platform.rs", "gpui_linux/src/linux/platform.rs", "gpui_macos/src/platform.rs"]) {
    assert.match(production(read(`${gpui}/${path}`)), /\bfn pointer_position\(&self\)/, `${path} answers cx.pointer_position()`);
  }
});
