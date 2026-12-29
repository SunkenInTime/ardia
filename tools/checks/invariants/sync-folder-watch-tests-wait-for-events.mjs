import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, read } from "../../../scripts/lib/gpui-source.mjs";

const notAnEventWait = /\bwith_changed_paths\(\s*Duration::from_millis\(\d+\)|\bshutdown_by\([^;]*;/g;
const shortEventWaits = (tests) =>
  [...tests.replace(notAnEventWait, "").matchAll(/\bDuration::from_(secs|millis)\((\d+)\)/g)]
    .filter(([, unit, amount]) => Number(amount) / (unit === "millis" ? 1000 : 1) < 60)
    .map(([wait]) => wait);

test("sync folder watch tests give a file event or a sync a minute or more, so a busy machine never fails them (#15805)", () => {
  const shared = read(`${app}/sync_engine/folder_watch.rs`);
  const tests = shared.slice(shared.indexOf("\nmod tests {"));
  assert.match(functionBody(tests, "sync_folder_watch_delivers_external_file_events_to_sync_engine"), /\bwrite_until_seen\(/, "the waits this rule covers are still in this file");
  assert.deepEqual(shortEventWaits(tests + read(`${app}/sync_engine/folder_watch/macos.rs`)), [], "wait with crate::folder_watch::write_until_seen, whose ceiling only a real hang reaches");
  for (const wait of ["rx.recv_timeout(std::time::Duration::from_millis(100))", "const EVENT_WAIT: Duration = Duration::from_secs(5);", "while started.elapsed() < Duration::from_secs(5) {}"]) {
    assert.equal(shortEventWaits(wait).length, 1, wait);
  }
  assert.deepEqual(shortEventWaits("let deadline = Instant::now() + Duration::from_secs(60);"), []);
});
