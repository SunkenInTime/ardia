import assert from "node:assert/strict";
import { test } from "node:test";
import { app, production, read } from "../../../scripts/lib/gpui-source.mjs";

const observe = "self.observe_browser(&window, kind, handle, cx);";
const attach = "self.coordinator.attach_app_window(&window, native, content);";

function check(source) {
  const shell = production(source);
  const observed = shell.indexOf(observe);
  assert.ok(observed >= 0 && shell.indexOf(attach) > observed, "a window's size is recorded before the engine hears of it, or extensions see a 0x0 window");
}

test("extensions hear a new window's size with the window", () => {
  const shell = read(`${app}/shell/mod.rs`);
  check(shell);
  assert.throws(() => check(shell.replace(observe, "").replace(attach, `${attach}\n${observe}`)), /0x0 window/);
});
