import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, production, read, rust } from "../../../scripts/lib/gpui-source.mjs";

const source = (path) => production(read(`third_party/gpui/${path}`));

test("XInput2 pointer positions are divided by 65536, not 65535 (#17817)", () => {
  for (const path of rust("third_party/gpui/gpui_linux/src")) {
    assert.doesNotMatch(production(read(path)), /u16::MAX as f(?:32|64)/, `${path}: use xi2_position for 16.16 fixed point`);
  }
});

test("a Wayland keyboard event never assumes a usable keymap (#17817)", () => {
  const client = source("gpui_linux/src/linux/wayland/client.rs");
  assert.doesNotMatch(client, /keymap(?:_state|\.state)\s*\.as_(?:ref|mut)\(\)\s*\.(?:unwrap|expect)\(/, "keys and modifiers can arrive before a keymap, or after one that failed to load");
  assert.doesNotMatch(client, /expect\("Failed to create keymap"\)/);
  assert.match(client, /let notify_modifiers = failed \|\| [\s\S]*?if notify_modifiers \{\s*this\.handle_modifiers_changed\(\);/, "a keymap that fails to load tells the window its held modifiers are gone");
  const changed = functionBody(client, "handle_modifiers_changed");
  assert.doesNotMatch(changed, /\breturn\b/, "the window hears about modifiers without a keymap too");
  assert.match(changed, /let \(modifiers, capslock\) = state\.keymap\.held\(\);/, "without a keymap nothing is held; a Rust test covers held()");
});

test("Windows calls whose BOOL isn't an error never log the last error (#17817)", () => {
  for (const path of rust("third_party/gpui/gpui_windows/src")) {
    assert.doesNotMatch(production(read(path)), /\b(?:FlashWindowEx|EnumThreadWindows)\([^;]*?\)\s*\.ok\(\)/, path);
  }
});

test("the macOS view asks which cursor shows before it sets one (#17817)", () => {
  const window = source("gpui_macos/src/window.rs");
  assert.match(window, /sel!\(cursorUpdate:\),\s*cursor_update as/);
  const body = functionBody(window, "cursor_update");
  assert.match(body, /native_views::native_view_sets_cursor[\s\S]*composition::native_view_sets_cursor/, "a page that picks its own cursor keeps it");
  assert.match(body, /current == native_cursor\(style\)[\s\S]*return;/);
});
