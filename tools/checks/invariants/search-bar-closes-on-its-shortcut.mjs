import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, production, read, ui } from "../../../scripts/lib/gpui-source.mjs";

test("Search with Little Ardia closes its bar without a global shortcut (#17881)", () => {
  const contexts = functionBody(production(read(`${ui}/keybindings/contexts.rs`)), "contexts_for") ?? "";
  assert.match(contexts, /Command::SearchWithLittleArdia, _\)\) => &\[APP_CONTEXT, SEARCH_BAR_CONTEXT\]/, "the bar's own window needs the shortcut that closes it");
  assert.match(functionBody(production(read(`${ui}/little_search.rs`)), "render") ?? "", /own_shortcut::listen\(root, cx\)/);
  const own = production(read(`${ui}/little_search/own_shortcut.rs`));
  assert.match(functionBody(own, "listen") ?? "", /\.key_context\(KEY_CONTEXT\)\s*\.on_action\(cx\.listener\(run\)\)/);
  assert.match(functionBody(own, "run") ?? "", /let held = gpui::key_repeats\(\) \|\| window\.last_key_down_held\(\) == Some\(true\);\s*if !held \{\s*bar\s*\.host\s*\.run_app_command\(/, "the keys that opened the bar must not close it while they are held");
});
