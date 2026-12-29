import assert from "node:assert/strict";
import { test } from "node:test";
import { block, functionBody, matches, production, read, state, ui } from "../../../scripts/lib/gpui-source.mjs";

test("Settings show the front window's own choice where a window can differ from the setting (#18312)", () => {
  const choices = matches(block(read(`${state}/windows.rs`), /pub struct BrowserWindow \{([\s\S]*?)\n\}/, "BrowserWindow"), /pub (\w+): Option</g);
  const settings = new Set(matches(read(`${state}/settings.rs`), /^ {4}(\w+): "\w+" =>/gm));
  const own = choices.filter((name) => settings.has(name));
  assert.deepEqual(own.toSorted(), ["auto_hide_tabs", "tab_layout"], "give a new choice a shown_… function in settings/front_window.rs");
  const front = production(read(`${ui}/settings/front_window.rs`));
  const panes = production(read(`${ui}/settings/panes.rs`));
  const fields = production(read(`${ui}/settings/panes/shortcut_fields.rs`));
  for (const name of own) {
    assert.match(functionBody(front, `shown_${name}`), new RegExp(`window_shown_by_settings\\(state\\)\\.map_or\\(\\s*state\\.settings\\.${name}\\b`));
  }
  assert.match(functionBody(panes, "tab_layout"), /\bshown_tab_layout\(&view\.state\)/);
  const control = functionBody(fields, "auto_hide_tabs_control");
  assert.match(control, /\bshown_auto_hide_tabs\(&view\.state\)[\s\S]*\bAction::SetAutoHideTabs\b/);
  assert.doesNotMatch(control, /\bsetting_toggle\(/);
});
