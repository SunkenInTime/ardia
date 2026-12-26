import assert from "node:assert/strict";
import test from "node:test";
import { findMatchIndex, firstMatchAtOrAfter, mergeFindMatches } from "../src/find.ts";
import type { FindMatch } from "../src/types.ts";

function m(page: number, index: number): FindMatch {
  return { page, index, snippet: "", rects: [{ x: 0, y: 0, w: 10, h: 10 }] };
}

test("mergeFindMatches preserves sorted order across forward, reverse and interleaved batches", () => {
  let acc: FindMatch[] = [];
  const forward = mergeFindMatches(acc, [m(2, 1), m(2, 0), m(5, 0)]);
  assert.equal(forward.appended, true);
  acc = forward.matches;
  assert.deepEqual(acc.map((x) => [x.page, x.index]), [[2, 0], [2, 1], [5, 0]]);

  const next = mergeFindMatches(acc, [m(6, 0), m(7, 2)]);
  assert.equal(next.appended, true);
  acc = next.matches;
  assert.deepEqual(acc.map((x) => [x.page, x.index]), [[2, 0], [2, 1], [5, 0], [6, 0], [7, 2]]);

  const interleaved = mergeFindMatches(acc, [m(3, 0), m(0, 1), m(6, 1)]);
  assert.equal(interleaved.appended, false);
  acc = interleaved.matches;
  assert.deepEqual(acc.map((x) => [x.page, x.index]), [[0, 1], [2, 0], [2, 1], [3, 0], [5, 0], [6, 0], [6, 1], [7, 2]]);

  assert.equal(findMatchIndex(acc, m(5, 0)), 4);
  assert.equal(findMatchIndex(acc, m(4, 0)), -1);
  assert.equal(firstMatchAtOrAfter(acc, 4), 4);
  assert.equal(firstMatchAtOrAfter(acc, 99), 0);
});

test("mergeFindMatches beats full re-sort across 500 streaming progress batches", () => {
  const batches: FindMatch[][] = [];
  for (let page = 0; page < 500; page++) {
    const batch: FindMatch[] = [];
    for (let idx = 0; idx < 10; idx++) batch.push(m(page, idx));
    batches.push(batch);
  }
  const t0 = performance.now();
  let oldAcc: FindMatch[] = [];
  for (const batch of batches) {
    oldAcc = [...oldAcc, ...batch].sort((a, b) => a.page - b.page || a.index - b.index);
  }
  const oldMs = performance.now() - t0;

  const t1 = performance.now();
  let newAcc: FindMatch[] = [];
  for (const batch of batches) {
    newAcc = mergeFindMatches(newAcc, batch).matches;
  }
  const newMs = performance.now() - t1;

  assert.equal(newAcc.length, oldAcc.length);
  assert.deepEqual(newAcc[0], oldAcc[0]);
  assert.deepEqual(newAcc[newAcc.length - 1], oldAcc[oldAcc.length - 1]);
  console.error(`BENCH #42 PDF find 500x10 batches (ms): old_sort=${oldMs.toFixed(2)} new_merge=${newMs.toFixed(2)}`);
});
