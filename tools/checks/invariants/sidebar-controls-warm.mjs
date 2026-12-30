import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, maskLiterals, production, read, ui } from "../../../scripts/lib/gpui-source.mjs";

test("hidden sidebar controls warm after the first frame and stay hidden until placement", () => {
  const body = (path, name) => functionBody(maskLiterals(production(read(path))), name) ?? "";
  const mac = "third_party/gpui/gpui_macos/src/window";
  const source = `${ui}/window/browser_window/store_draw.rs`;
  const first = body(source, "first_sync");
  assert.match(first, /on_next_frame\([\s\S]*?\.defer\([\s\S]*?\.prepare_sidebar_peek\(/);
  const peek = body(source, "prepare_sidebar_peek");
  assert.match(peek, /!self\.has_sidebar\(\) \|\| !self\.state\.auto_hides_tabs\(\w+\)\s*\{\s*return;/);
  assert.match(peek, /self\.look\.glass[\s\S]*?layout\.sidebar_field[\s\S]*?window\.prepare_liquid_glass\(/);
  assert.match(peek, /background_executor\(\)[\s\S]*?Priority::Low[\s\S]*?prerender_masks\(/);
  assert.match(body(mac + ".rs", "prepare_liquid_glass"), /after_window_callbacks\([\s\S]*?prepare_control\(/);
  const glass = mac + "/liquid_glass.rs";
  assert.match(body(glass, "new_control"), /setHidden\(true\)/);
  assert.match(body(glass, "prepare_control"), /prepare_control_view\([\s\S]*?entries\.is_empty\(\)[\s\S]*?entries\.push\(entry\)/);
  assert.match(body(glass, "prepare_control_view"), /new_control\([\s\S]*?layout_subtree\([\s\S]*?PoolEntry::spare\(/);
});
