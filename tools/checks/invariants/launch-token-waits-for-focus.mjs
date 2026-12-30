import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

test("a Wayland launch token goes to a window that asks for focus, and the front window opens last where new windows take the keyboard (#18789)", () => {
  const wayland = production(read("third_party/gpui/gpui_linux/src/linux/wayland/client.rs"));
  assert.doesNotMatch(wayland, /startup_activation_token\s*\.\s*take\(\)/);
  assert.match(functionBody(wayland, "activate_launch_surface"), /\blaunch_token\.take_if\(\|_\| focus\)/);
  const shell = production(read(`${app}/shell/mod.rs`));
  assert.match(shell, /if Shell::new_windows_take_the_keyboard\(\) \{\s*coordinator\.open_the_front_window_last\(\);\s*\}\s*coordinator\.start\(\);/);
});
