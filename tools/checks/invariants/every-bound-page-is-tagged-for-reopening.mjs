import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, production, read, rust } from "../../../scripts/lib/gpui-source.mjs";

test("every page gets its reopening tag where it gets its tab (#17917)", () => {
  const sources = new Map(rust(app).map((path) => [path, production(read(path))]));
  const using = (pattern) => [...sources].flatMap(([path, code]) => Array(code.match(pattern)?.length ?? 0).fill(path));
  const binds = /\b(?:bridge|bridge\s*\.lock\(\))\s*\.tabs\s*\.insert\(/g;
  assert.deepEqual(using(binds), [`${app}/reconcile.rs`], "a page is given to a tab only in bind_tab_with; another place would skip the tag, and the tab would reopen without its history");
  const bind = functionBody(sources.get(`${app}/reconcile.rs`), "bind_tab_with") ?? "";
  assert.match(bind, binds);
  assert.match(bind, /^ {12}if listed\.is_some_and\(\|listed\| !listed\.is_incognito\(\)\) \{\s*bridge\.lifecycle\.history_pages\.bind\(tab\);/m);
  assert.match(bind, /^ {8}if let Some\(info\) = native\.or_else\(\|\| engine\.as_ref\(\)\?\.tab_info\(engine_tab\)\.ok\(\)\) \{\s*self\.note_group_tab\(tab, &info\);/m, "whatever way the page opened");
  const groups = sources.get(`${app}/chromium_groups.rs`);
  assert.match(functionBody(groups, "note_group_tab") ?? "", /^ {8}self\.tag_for_restore\(tab, info\.tab_id\);/m);
  assert.match(functionBody(groups, "note_inserted_group_tab") ?? "", /self\.note_group_tab\(tab, &info\);/);
  assert.match(sources.get(`${app}/events_pump.rs`), /self\.note_inserted_group_tab\(&known, tab\);/, "a page that was still opening is tagged once it has its number");
  assert.deepEqual(using(/"ac_tab_restore_tag"/g), [`${app}/saved_history.rs`]);
});
