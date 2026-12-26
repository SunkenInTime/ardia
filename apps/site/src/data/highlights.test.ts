import assert from "node:assert/strict";
import { test } from "node:test";
import { highlight, including, result } from "./highlights.ts";

const row = { deltaText: "5.7× faster", ardiaText: "310 ms", rivalText: "1,795 ms" };

test("a measured row becomes a highlight and a result", () => {
  assert.deepEqual(highlight(row, "Cold launch to window"), [{ figure: "5.7× faster", label: "Cold launch to window (310 ms vs 1,795 ms)" }]);
  assert.deepEqual(result(row, "cold launch"), ["5.7× faster cold launch (310 ms vs 1,795 ms)"]);
});

test("a row the benchmark no longer has leaves no claim behind", () => {
  assert.deepEqual(highlight(undefined, "Cold launch to window"), []);
  assert.deepEqual(result(undefined, "cold launch"), []);
  assert.equal(including([], "en-US"), "");
});

test("the results that are left read as a list", () => {
  assert.equal(including(["a"], "en-US"), " — including a");
  assert.equal(including(["a", "b"], "en-GB"), " — including a and b");
  assert.equal(including(["a", "b", "c"], "en-GB"), " — including a, b and c");
  assert.equal(including(["a", "b", "c"], "en-US"), " — including a, b, and c");
});
