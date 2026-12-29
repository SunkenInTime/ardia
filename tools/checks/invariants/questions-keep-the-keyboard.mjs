import assert from "node:assert/strict";
import { globSync } from "node:fs";
import { test } from "node:test";
import { maskLiterals, production, read, root } from "../../../scripts/lib/gpui-source.mjs";

const holders = ["third_party/gpui/gpui_macos/src/window/keyboard_holder.rs", "crates/engine/src/macos/keyboard_holder.h"];
const question = "(NSApp.modalWindow ??";
const native = (text) => text.replace(/@selector\([^)]*\)/g, "");
const gives = {
  rs: (text) => maskLiterals(production(text)).match(/\bmakeKey(?:AndOrderFront|Window)\b/g),
  mm: (text) => native(text).match(/\bmakeKey(?:AndOrderFront|Window)\b/g),
  h: (text) => native(text).match(/\bmakeKey(?:AndOrderFront|Window)\b/g),
  swift: (text) => text.split("\n").filter((line) => /\bmakeKey(?:AndOrderFront|Window)?\(/.test(line) && !line.includes(question)),
};

test("no Mac window takes the keyboard from a question that blocks the app (#17916, #17965)", () => {
  const files = globSync(["third_party/gpui/gpui_macos/src/**/*.rs", "crates/*/src/**/*.{rs,mm,h}", "crates/*/swift/**/*.swift"], { cwd: root });
  assert.ok(files.length > 500, "the Mac sources are found");
  const direct = files.filter((path) => !holders.includes(path) && gives[path.split(".").pop()](read(path))?.length);
  assert.deepEqual(direct, [], "Escape and Return would go to the window behind: use show_in_front_with_keyboard or give_keyboard, and ardia_keyboard:: in Objective-C++");
  for (const holder of holders) assert.match(read(holder), /\bmodalWindow\b/, `${holder} asks AppKit whether a question is open`);
});
