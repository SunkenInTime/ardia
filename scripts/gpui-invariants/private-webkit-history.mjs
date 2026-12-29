import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, production, read } from "../lib/gpui-source.mjs";

test("a private WebKit tab's history stays in memory and ends with its window (#16956)", () => {
  const lists = "crates/ardia-webkit/src/page_safety/private_lists.rs";
  const code = production(read(lists));
  assert.doesNotMatch(code, /std::fs|ardia_fs|opened_file|queue_history|history_folder|PathBuf|telemetry|log::/, "nothing from a private list is written, logged or sent");
  assert.match(functionBody(production(read("crates/ardia-webkit/src/page_safety.rs")), "history_snapshot") ?? "", /if private \{\s*return None;/, "and never reaches the history files");
  assert.match(functionBody(production(read("crates/ardia-webkit/src/page/macos/leaving.rs")), "let_go_of_tab") ?? "", /private_lists::keep_as_it_closes\(delegate, None\);/, "a private tab that sleeps keeps its list");
  const configuration = production(read("crates/ardia-webkit/src/page/macos/configuration.rs"));
  assert.match(functionBody(configuration, "end_private_session") ?? "", /private_lists::clear\(base, None\);/, "the list goes with the private window");
  assert.match(functionBody(configuration, "clear_browsing_data") ?? "", /if history \{\s*private_lists::clear\(profile, since_ms\);\s*\}/, "clearing history drops the private lists of that profile, whichever window asks");
  assert.match(functionBody(code, "keep_as_it_closes") ?? "", /s\.private\s*&& s\.history_generation\.is_some\(\)\s*&& s\.history_generation == open_history\(&profile\)/, "a page that was open during a clear keeps no list from before it");
  assert.match(code, /pub\(super\) fn clear\([^}]*forget_open_history\(&session\(profile\)\);/, "a clear reaches the pages that are still open, too");
});

test("WebKit sleep requires retained history and a gated wake cannot consume it (#18910)", () => {
  const body = (file, name) => functionBody(production(read(`crates/ardia-webkit/src/${file}.rs`)), name) ?? "";
  const sleep = functionBody(production(read("crates/ardia-app/src/webkit/tabs/sleep.rs")), "webkit_page_rests") ?? "";
  assert.match(sleep, /page::prepare_sleep\([\s\S]*KeptAwake::Other[\s\S]*self\.mark_page_awake/, "refusal keeps the page live and the tab awake");
  const prepare = body("page/macos/leaving", "prepare_sleep");
  assert.match(prepare, /first_load\.waiting\(\)[\s\S]*private_lists::keep_as_it_closes[\s\S]*saved_lists::queue_save/, "both stores must accept the snapshot before teardown");
  assert.doesNotMatch(body("page_safety", "history_to_restore"), /private_lists::take/);
  assert.match(body("page/macos/lifecycle", "restore"), /if restored[\s\S]*private_lists::restored/, "only successful restoration releases the saved private list");
  for (const file of ["private_lists", "saved_lists"]) {
    assert.doesNotMatch(production(read(`crates/ardia-webkit/src/page_safety/${file}.rs`)), /min_by_key/, "never evict another sleeping tab");
  }
});

test("a replacement document releases private history only on a live commit (#18910)", () => {
  const safety = production(read("crates/ardia-webkit/src/page_safety.rs"));
  assert.match(functionBody(safety, "committed") ?? "", /private_lists::committed\(delegate, web\)/);
  const code = production(read("crates/ardia-webkit/src/page_safety/private_lists.rs"));
  const commit = functionBody(code, "committed") ?? "";
  assert.match(commit, /!.*first_load\.waiting\(\)/);
  assert.match(commit, /owns_view\(tab, web\)/);
  assert.match(commit, /!s\.showing_error/);
});
