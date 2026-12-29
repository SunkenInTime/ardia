import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, production, read, rust } from "../../../scripts/lib/gpui-source.mjs";

const sync = "crates/sync/src";
const bodyOf = (path, name) => functionBody(production(read(path)), name) ?? assert.fail(`${path} has no function ${name}: name the one that does its work now`);

test("every save of sync's state follows the computer's clock first (#17717)", () => {
  const commit = bodyOf(`${sync}/commits.rs`, "commit");
  assert.match(commit, /follow_before_saving\([\s\S]*let mut store = handle\.lock\(\)/, "a clock that jumped since the last look moves the waits in this very save, or a restart loses it");
  assert.match(commit, /setup_at: doc\.lock\(\)\.setup_at,[\s\S]*replay::clock_entries\(head, scopes, &step\.deltas\)[\s\S]*note_clock_moves_saved\(&head\.scopes, scopes\)/, "every save takes the moved waits of the other scopes along, and none of their pending changes");
});

test("sync reads both clocks from one source that a test can replace (#17717)", () => {
  const readers = rust(sync).filter((path) => /Clocks::read\b/.test(production(read(path))));
  assert.deepEqual(readers, [`${sync}/outside.rs`], "take them from writer.outside().clocks()");
  const options = production(read("crates/mobile-sync/src/engine.rs")).split("pub struct EngineOptions {")[1]?.split("\n}")[0] ?? assert.fail("EngineOptions is gone");
  assert.match(options, /pub clocks: ClockSource,/);
  assert.doesNotMatch(options, /\bnow:/, "a caller that moves the wall clock alone looks like one with a corrected clock");
});

test("a copy of a sync scope that is put back keeps its clock (#17717)", () => {
  const lib = `${sync}/lib.rs`;
  assert.match(bodyOf(lib, "load_saved_state"), /map\(ScopeState::clone_with_clock\)/, "a plain clone forgets the clock, so a jump right after launch goes unnoticed");
  assert.match(bodyOf(lib, "add_remote_profile_if"), /clone_with_clock\(\)[\s\S]*put_back\(scopes, prior_scopes\)/, "a copy that goes back must know which jumps it already followed");
  assert.doesNotMatch(production(read(lib)), /\bscopes\.clone\(\)/, "copy each scope with clone_with_clock");
});
