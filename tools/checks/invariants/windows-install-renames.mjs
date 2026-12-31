import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

test("plugin and update installers allow Windows to release staged files before giving up (#18794)", () => {
  const installers = [
    "desktop_update_worker",
    "plugins/official",
    "plugins/official/tree",
    "plugins/programs",
    "plugins/v3/official",
    "plugins/v3/staging",
  ];
  const unguarded = installers.filter((file) =>
    /\bfs::rename\s*\(/.test(production(read(`crates/app/src/${file}.rs`))),
  );
  assert.deepEqual(unguarded, [], "use fs::rename_with_retry for placement and rollback");
  const lease = functionBody(read("crates/app/src/plugins/after_update.rs"), "publish_lease");
  assert.match(lease, /\brename_with_retry\s*\(/);
  const exclusive = functionBody(read("crates/app/src/library_actions/windows.rs"), "exclusive_rename_path");
  assert.match(exclusive, /retry_windows_rename[\s\S]*MoveFileExW\(from\.as_ptr\(\), to\.as_ptr\(\), 0\)/);
  const durable = read("crates/fs/src/durable/windows.rs");
  for (const operation of ["rename_over_readers", "move_over"]) {
    assert.match(durable, new RegExp(`retry_windows_rename\\(\\s*\\|\\|\\s*${operation}\\(`));
  }
});
