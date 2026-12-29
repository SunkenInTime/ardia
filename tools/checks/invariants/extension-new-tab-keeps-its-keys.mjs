import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, production, read, ui } from "../../../scripts/lib/gpui-source.mjs";

const keysFile = `${ui}/window/extension_new_tab_keys.rs`;
const windowFile = `${ui}/window/browser_window.rs`;
const followFile = `${ui}/window/browser_window/key_follow.rs`;

function problems(source) {
  const found = [];
  const keys = production(source(keysFile));
  for (const name of ["extension_new_tab_taking_keys", "keep_keys_off_an_extension_new_tab"]) {
    if (!/\bself\s*\.shown_extension_new_tab\(\)/.test(functionBody(keys, name) ?? "")) {
      found.push(`${name} asks shown_extension_new_tab, so typing and the X11 focus agree on the page`);
    }
  }
  const drawn = functionBody(production(source(windowFile)), "render") ?? "";
  const followed = functionBody(production(source(followFile)), "follow_who_takes_keys") ?? "";
  if (!/\bself\.follow_who_takes_keys\(window, cx\);/.test(drawn) || !/\bself\.keep_keys_off_an_extension_new_tab\(window, cx\);/.test(followed)) {
    found.push("BrowserWindowView::render follows the shown page, or X11 hands the keys to the page under the pointer");
  }
  return found;
}

test("an extension's new tab page never leaves its keys to the page under the pointer", () => {
  assert.deepEqual(problems(read), []);
});

test("the check notices when the draw stops following the page or the two rules part", () => {
  const without = (file, from, to) => (path) => {
    const text = read(path);
    if (path !== file) return text;
    assert.ok(text.includes(from), `${file} contains ${from}`);
    return text.replace(from, to);
  };
  assert.equal(problems(without(windowFile, "self.follow_who_takes_keys(window, cx);", "")).length, 1);
  assert.equal(problems(without(followFile, "self.keep_keys_off_an_extension_new_tab(window, cx);", "")).length, 1);
  assert.equal(problems(without(keysFile, "let leaves = self.shown_extension_new_tab().is_none();", "let leaves = true;")).length, 1);
});
