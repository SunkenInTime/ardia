import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, production, read, rust } from "../../../scripts/lib/gpui-source.mjs";

const source = (path) => production(read(`third_party/gpui/${path}`));

test("an X11 keymap is only read where a null one is refused (#19443)", () => {
  const reads = /\b(?:keymap|state)_new_from_device\(/g;
  for (const path of rust("third_party/gpui/gpui_linux/src")) {
    const code = production(read(path));
    const checked = path.endsWith("/x11/client.rs") ? functionBody(code, "read_xkb_state") : "";
    assert.equal([...code.matchAll(reads)].length, [...checked.matchAll(reads)].length, `${path}: use read_xkb_state`);
  }
  const body = functionBody(source("gpui_linux/src/linux/x11/client.rs"), "read_xkb_state");
  assert.match(body, /!keymap\.get_raw_ptr\(\)\.is_null\(\)[\s\S]*state_new_from_device\([\s\S]*!state\.get_raw_ptr\(\)\.is_null\(\)/);
});

test("a Wayland window takes its size and scale from changed_size_and_scale (#19443)", () => {
  const window = source("gpui_linux/src/linux/wayland/window.rs");
  const body = functionBody(window, "set_size_and_scale");
  assert.match(body, /changed_size_and_scale\(current, size, scale\)/);
  assert.equal([...window.matchAll(/\bbounds\.size = /g)].length, [...body.matchAll(/\bbounds\.size = /g)].length, "no other code sets a window's size");
});

test("a software Vulkan that can't draw into the window is tried last (#19443)", () => {
  const body = functionBody(source("gpui_wgpu/src/wgpu_context.rs"), "select_adapter_and_device");
  assert.match(body, /Self::sort_adapters\([^;]*\);\s*crate::fast::old_mesa::try_last\(&mut adapters, \|adapter\| \{?\s*presents_nothing\(adapter, surface\)\s*\}?\);/);
});
