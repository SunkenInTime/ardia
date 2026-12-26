import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, production, read } from "../lib/gpui-source.mjs";

test("a private WebKit tab's history stays in memory and ends with its window (#16956)", () => {
  const lists = "crates/ardia-webkit/src/page_safety/private_lists.rs";
  const code = production(read(lists));
  assert.doesNotMatch(code, /std::fs|ardia_fs|opened_file|queue_history|history_folder|PathBuf|telemetry|log::/, "nothing from a private list is written, logged or sent");
  assert.match(functionBody(production(read("crates/ardia-webkit/src/page_safety.rs")), "history_snapshot") ?? "", /if private \{\s*return None;/, "and never reaches the history files");
  assert.match(functionBody(production(read("crates/ardia-webkit/src/page/macos/leaving.rs")), "let_go_of_tab") ?? "", /private_lists::keep_as_it_closes\(delegate\);/, "a private tab that sleeps keeps its list");
  const configuration = production(read("crates/ardia-webkit/src/page/macos/configuration.rs"));
  assert.match(functionBody(configuration, "end_private_session") ?? "", /private_lists::clear\(base, None\);/, "the list goes with the private window");
  assert.match(functionBody(configuration, "clear_browsing_data") ?? "", /if history \{\s*private_lists::clear\(profile, since_ms\);\s*\}/, "clearing history drops the private lists of that profile, whichever window asks");
  assert.match(functionBody(code, "keep_as_it_closes") ?? "", /s\.private && s\.history_generation == open_history\(&profile\)/, "a page that was open during a clear keeps no list from before it");
  assert.match(code, /pub\(super\) fn clear\([^}]*forget_open_history\(&session\(profile\)\);/, "a clear reaches the pages that are still open, too");
});
