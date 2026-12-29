import assert from "node:assert/strict";
import test from "node:test";
import { premainOf, PREMAIN_ROW_NAMES } from "./premain.mjs";
import { summary } from "./native-summary.mjs";

const launchedAt = 1_000_000;

test("a launch's pre-main time and its off-CPU share come from acmark's mark", () => {
  const marks = [{ content: launchedAt + 400, window: 7 }, { premain: 2400, premainCpu: 150, started: launchedAt + 20 }];
  assert.deepEqual(premainOf(marks, launchedAt), { premain: 2400, premainOffCpu: 2250 });
});

test("CPU time at or past the wall time leaves no off-CPU time", () => {
  assert.deepEqual(premainOf([{ premain: 40, premainCpu: 41, started: launchedAt }], launchedAt), { premain: 40, premainOffCpu: 0 });
  assert.deepEqual(premainOf([{ premain: 40, premainCpu: 40, started: launchedAt }], launchedAt), { premain: 40, premainOffCpu: 0 });
});

test("no mark, a mark from an earlier process, or a broken mark measures nothing", () => {
  const nothing = { premain: NaN, premainOffCpu: NaN };
  assert.deepEqual(premainOf([], launchedAt), nothing);
  assert.deepEqual(premainOf([{ premain: 30, premainCpu: 5, started: launchedAt - 60_000 }], launchedAt), nothing);
  assert.deepEqual(premainOf([{ premain: -1, premainCpu: 5, started: launchedAt }], launchedAt), nothing);
  assert.deepEqual(premainOf([{ premain: 30, premainCpu: 5 }], launchedAt), nothing);
  assert.deepEqual(premainOf([{ premain: 30, started: launchedAt }], launchedAt), { premain: 30, premainOffCpu: NaN });
});

test("the launch rows carry pre-main and its off-CPU share, leaving out launches without a mark", () => {
  const launch = [
    { window: 300, withContent: 320, js: NaN, firstPaint: 500, firstFrame: 510, premain: 30, premainOffCpu: 12 },
    { window: 310, withContent: 330, js: NaN, firstPaint: 520, firstFrame: 530, premain: 50, premainOffCpu: 20 },
    { window: 305, withContent: 325, js: NaN, firstPaint: 515, firstFrame: 525 },
  ];
  const rows = new Map(summary({ launch, session: [] }).map((r) => [r.name, r]));
  assert.deepEqual(rows.get(PREMAIN_ROW_NAMES.premain).values, [30, 50]);
  assert.equal(rows.get(PREMAIN_ROW_NAMES.premain).median, 40);
  assert.deepEqual(rows.get(PREMAIN_ROW_NAMES.offCpu).values, [12, 20]);
});
