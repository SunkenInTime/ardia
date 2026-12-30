import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

test("history deletes reach Chromium only after checking for surviving addresses (#19320)", () => {
  const body = (file, name) => functionBody(production(read(`crates/${file}.rs`)), name) ?? "";
  const sync = body("sync/src/adapters/history", "apply");
  assert.match(sync, /name_every_address\([^]*engine_deletions\([^]*whole_pages\(/);
  const actions = "app/src/library_actions/browsing_data";
  assert.match(body(actions, "delete_engine_history_urls"), /engine_deletions\([^]*\.delete_urls\(/);
  for (const caller of [body(actions, "forget_history_in_engine"), body("app/src/control_ops/history", "delete_in_engine")]) {
    assert.match(caller, /\.delete_engine_history_urls\(/);
    assert.doesNotMatch(caller, /\.delete_urls\(/);
  }
});
