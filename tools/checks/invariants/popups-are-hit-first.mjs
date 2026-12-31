import assert from "node:assert/strict";
import { test } from "node:test";
import { files, functionBody, production, read, rustFns } from "../../../scripts/lib/gpui-source.mjs";

const gpui = "third_party/gpui/gpui/src";
const ordered = {
  [`${gpui}/window.rs`]: ["holder_ids", "try_each_hitbox_last_painted_first"],
  [`${gpui}/window/native_view.rs`]: ["hit_test_native_view"],
  [`${gpui}/fast/a11y.rs`]: ["click_position"],
  [`${gpui}/fast/composition.rs`]: ["hit_test"],
  [`${gpui}/fast/layers/lists.rs`]: ["foretold_hit_test", "foretold_hit_test_with_popups"],
};
const topDown = /\bhitboxes(?:\s*\[[^\]]*\])?\s*\.iter\(\)(?:\s*\.enumerate\(\))?\s*\.(?:rev|rposition|rfind)\(/;
const walkers = (code) => [...new Set(rustFns(code).filter(({ body }) => topDown.test(body)).map(({ name }) => name))].sort();

test("hit tests take the order popups are shown in, not the order hitboxes were prepainted in (#19980)", () => {
  const found = Object.fromEntries(
    files(gpui, (path) => path.endsWith(".rs") && !path.endsWith("_tests.rs"))
      .map((path) => [path, walkers(production(read(path)))])
      .filter(([, names]) => names.length),
  );
  assert.deepEqual(found, ordered, "walk a frame's hitboxes with for_each_hitbox_front_to_back, which tries popups first");
  const body = (path, name) => functionBody(production(read(`${gpui}/${path}`)), name);
  assert.match(body("window.rs", "for_each_hitbox_front_to_back"), /for in_popup in \[true, false\]/);
  assert.match(body("fast/composition.rs", "finish_input"), /\.stacked_indices\(/);
  assert.match(body("fast/layers/lists.rs", "foretold_hit_test"), /foretold_hit_test_with_popups\(/);
});

test("the check for hit order sees each way to walk hitboxes from the last one down", () => {
  for (const code of [
    "fn a() {\n    for hitbox in self.hitboxes.iter().rev() {}\n}",
    "fn a() {\n    frame\n        .hitboxes\n        .iter()\n        .rposition(|hitbox| hitbox.id == id);\n}",
    "fn a() {\n    for (index, hitbox) in frame.hitboxes.iter().enumerate().rev() {}\n}",
    "fn a() {\n    hitboxes[..rows_at.start].iter().rev();\n}",
  ]) assert.deepEqual(walkers(code), ["a"], code);
  assert.deepEqual(walkers("fn a() {\n    frame.for_each_hitbox_front_to_back(|_, _| flow);\n    frame.hitboxes.iter().map(area);\n}"), []);
});
