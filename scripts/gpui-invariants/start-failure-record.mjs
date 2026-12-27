import assert from "node:assert/strict";
import { test } from "node:test";
import { read } from "../lib/gpui-source.mjs";

test("the app reads the very record of a failed start that the Windows launcher writes", () => {
  const launcher = read("scripts/windows/engine/src/ardia/win/start_failure.h");
  const app = read("crates/ardia-app/src/launch_guard.rs");
  const file = launcher.match(/kRecordFile\[\] = L"([^"]+)"/)?.[1];
  assert.ok(file, "start_failure.h names no file for its record");
  const saved = read("scripts/windows/engine/src/ardia/win/main.cc").match(/base::File record\([\s\S]*?\);/)?.[0] ?? "";
  assert.match(saved, /kRecordFile[\s\S]*FLAG_CREATE \|/, "a failed start never replaces a record the app may be reading");
  assert.equal(app.match(/START_FAILURE: &str = "([^"]+)"/)?.[1], file);
  const kinds = (source, block) => [...(source.match(block)?.[0] ?? "").matchAll(/"([a-z]+)"/g)].map((kind) => kind[1]);
  const written = kinds(launcher, /const std::string name =[\s\S]*?;/);
  assert.equal(written.length, 3);
  assert.deepEqual(kinds(app, /\["library"[^\]]*\]/), written);
  const left = read("packages/core-rs/crates/ardia-shell-migration/src/names.rs");
  assert.ok(left.includes(`"${file}"`), "a move to another shell leaves the record behind");
});
