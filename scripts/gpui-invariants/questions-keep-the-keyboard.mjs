import assert from "node:assert/strict";
import { test } from "node:test";
import { production, read, rust } from "../lib/gpui-source.mjs";

const source = "third_party/gpui/gpui_macos/src";
const holder = `${source}/window/keyboard_holder.rs`;

test("no Mac window takes the keyboard from a question that blocks the app (#17916)", () => {
  const direct = rust(source).filter((path) => path !== holder && /\bmakeKeyAndOrderFront\b/.test(production(read(path))));
  assert.deepEqual(direct, [], "Escape and Return would go to the window behind: use keyboard_holder::show_in_front_with_keyboard");
  assert.match(production(read(holder)), /\.modalWindow\(\)/, "it asks AppKit whether a question is open");
});
