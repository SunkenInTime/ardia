import assert from "node:assert/strict";
import { test } from "node:test";
import { files, functionBody, production, read } from "../lib/gpui-source.mjs";

test("sync lets go of a held key in one place, after the removal of the files it opens is flushed (#17516)", () => {
  const holds = "crates/ardia-sync/src/store/migrate/holds.rs";
  const sources = files("crates/ardia-sync/src", (path) => path.endsWith(".rs"));
  const removals = sources.flatMap((path) => (production(read(path)).match(/remove\([^;]*KEYS_HELD/g) ?? []).map(() => path));
  assert.deepEqual(removals, [holds], "let go of held keys through release_held_keys");
  const release = functionBody(production(read(holds)), "release_held_keys") ?? "";
  assert.match(release, /sealed_legacy_left\([\s\S]*flush_removed_legacy\(fs, data_dir\)[\s\S]*\?;[\s\S]*store\.commit\([\s\S]*remove\(&root\.join\(KEYS_HELD\)\)/, "a file whose removal isn't flushed can come back after a power cut, so flush before the key goes");
  const writer = production(read("crates/ardia-sync/src/store/writer.rs"));
  for (const name of ["stop", "run_effects"]) assert.match(functionBody(writer, name) ?? "", /migrate::keys_wait\(/, `${name} keeps every key until the held ones are let go`);
});
