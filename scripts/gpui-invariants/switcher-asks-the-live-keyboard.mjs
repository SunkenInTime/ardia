import assert from "node:assert/strict";
import { test } from "node:test";
import { files, functionBody, production, read } from "../lib/gpui-source.mjs";

test("the tab switcher asks for the keys that are down now, and closes in one place (#17681)", () => {
  const asks = files("crates/ardia-ui/src", (path) => path.endsWith(".rs") && !path.includes("/tests/"))
    .flatMap((path) => (production(read(path)).match(/\.switcher_keys_held\([^;{]*?\)\)/g) ?? []).map((call) => [path, call]));
  assert.ok(asks.length >= 2, "the calls to switcher_keys_held moved: update this check");
  for (const [path, call] of asks) assert.match(call, /window\.live_modifiers\(\)/, `${path}: a queued shortcut can run after its key went up, so pass window.live_modifiers()`);
  const linux = functionBody(production(read("crates/ardia-app/src/popup_host/platform.rs")), "switcher_keys_held") ?? "";
  assert.match(linux, /keys_held_in\([\s\S]*&live/, "Linux must answer from the live keys, never with a fixed value");
  const x11 = functionBody(production(read("third_party/gpui/gpui_linux/src/linux/x11/window.rs")), "live_modifiers") ?? "";
  assert.match(x11, /query_pointer\(/, "only the X server knows about a release that is still on its way");
  const client = production(read("third_party/gpui/gpui_linux/src/linux/x11/client.rs"));
  assert.match(client, /state\.keyboard_focused_window = Some\(event\.event\);[\s\S]*?modifiers_not_told\([\s\S]*?PlatformInput::ModifiersChanged[\s\S]*?Event::FocusOut/, "a window that gets the keyboard hears which keys are already down, or their release is no change and gets dropped");
  const focus = production(read("crates/ardia-ui/src/window/browser_window/switcher_focus.rs"));
  for (const name of ["commit_switcher_opened_after_release", "switcher_modifiers_changed", "commit_switcher_after_queued_keys"]) {
    assert.match(functionBody(focus, name) ?? "", /commit_switcher_unless_keys_wait\(/, `${name} waits for steps that were pressed before the release`);
  }
});
