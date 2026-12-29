import assert from "node:assert/strict";
import { test } from "node:test";
import { realWorldBench as bench } from "./realWorldBench.ts";

test("every score is at least its share of passed tasks and at most 100", () => {
  for (const run of bench.runs) {
    for (const row of run.results) {
      assert.ok(row.score >= (row.passes * 100) / bench.tasks && row.score <= 100, row.name);
    }
  }
});
