import assert from "node:assert/strict";
import { test } from "node:test";
import { app, maskLiterals, production, read, rust, rustFns } from "../../../scripts/lib/gpui-source.mjs";

test("a question is asked in the window with the keyboard, also while a page has it", () => {
  const direct = rust(app).flatMap((path) => rustFns(maskLiterals(production(read(path))))
    .filter((fn) => !fn.test && /\bcx\s*\.\s*active_window\(/.test(fn.body))
    .map((fn) => `${path.slice(app.length + 1)}::${fn.name}`));
  assert.deepEqual(direct.sort(), [
    "front_window.rs::follow_front_window",
    "graphics_report.rs::lines",
    "shell/downloads.rs::window_to_ask",
    "shell/macos.rs::ask_about_quitting_with_downloads",
    "shell/mod.rs::follow_key_utility",
    "shell/mod.rs::follow_platform_focus",
    "text_services.rs::apply",
  ], "on Windows cx.active_window() is None while a page has the keyboard: pick a question's window with Shell::window_to_ask, and find the keyboard with page_keyboard::window_with_keyboard");
});
