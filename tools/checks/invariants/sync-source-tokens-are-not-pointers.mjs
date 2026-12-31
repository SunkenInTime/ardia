import assert from "node:assert/strict";
import { test } from "node:test";
import { production, read, rust, sync } from "../../../scripts/lib/gpui-source.mjs";

const rawPointer = /\bArc\s*::\s*(?:<[^;{}]*>\s*::\s*)?as_ptr\b/;

test("the sync guard catches spaced and generic Arc pointer calls", () => {
  for (const call of ["Arc::as_ptr(&snap)", "Arc :: as_ptr(&snap)", "std::sync::Arc::<Vec<T>>::as_ptr(&snap)"]) {
    assert.match(call, rawPointer);
  }
  assert.doesNotMatch("Arc::ptr_eq(&a, &b)", rawPointer);
});

test("sync adapters never identify state by a raw Arc pointer (#18483)", () => {
  const offenders = rust(`${sync}/adapters`).filter((path) => rawPointer.test(production(read(path))));
  assert.deepEqual(
    offenders,
    [],
    "use AdapterMemory::source_token so freed Arc addresses cannot collide with newer snapshots",
  );
});
