import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, production, read } from "../lib/gpui-source.mjs";

test("Windows brings a Little Ardia asked for in another app to the front, and makes up a key press only when refused", () => {
  assert.match(production(read(`${app}/shell/windows.rs`)), /const NEW_WINDOWS_ASK_FOR_THE_FRONT: bool = true;/);
  assert.match(
    production(read(`${app}/shell/mod.rs`)),
    /Self::NEW_WINDOWS_ASK_FOR_THE_FRONT\s*&& crate::window_present::asked_from_another_app\(background, opening\.as_ref\(\)\)/,
  );
  const activate = functionBody(production(read("third_party/gpui/gpui_windows/src/window.rs")), "activate");
  const asked = activate.search(/if SetForegroundWindow\(hwnd\)\.as_bool\(\) && GetForegroundWindow\(\) == hwnd \{\s*return;/);
  assert.ok(asked > 0 && asked < activate.indexOf("SendInput("), "the plain request comes first");
});
