import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { pressureVerdict, swipeSeed, swipeLaps, switchTimes } from "./pressure-ratchet.mjs";
import { nextCaptureMs, runPressureRatchet, stats, summarize, withPagePressure } from "./cpu-pressure.mjs";

test("nearest ranks include the slowest frame and keep missing inputs distinct from zero", () => {
  assert.deepEqual(stats([]), { n: 0, p50: null, p95: null, p99: null, max: null });
  assert.deepEqual(stats(Array.from({ length: 100 }, (_, i) => 100 - i)), { n: 100, p50: 50, p95: 95, p99: 99, max: 100 });
});

test("only submitted draws inside the measurement range count as frames", () => {
  const frame = (ts, dur, tid = 1) => ({ name: "frame.main", tid, pid: 123, ts, dur });
  const pair = (ts, dur) => [frame(ts, dur), { ...frame(ts, dur - 1000), name: "frame.main.draw" }];
  const summary = summarize([
    ...pair(9999, 700000),
    ...pair(10000, 8100),
    frame(10000, 420000, 2),
    frame(19000, 360000),
    ...pair(20000, 17000),
    { ...frame(20000, 18250), name: "frame.main.input" },
    ...pair(40000, 50000),
  ], [{ start: 10, end: 40, dropped: 4 }]);
  assert.deepEqual(summary.submitMs, stats([8.1, 17]));
  assert.equal(summary.drawMs.n, 2);
  assert.equal(summary.overBudget, 1);
  assert.equal(summary.missed120HzSlots, 2);
  assert.equal(summary.reportedDrops, 4);
  assert.equal(summary.inputToSubmitMs.p50, 18.25);
  assert.equal(summary.scrollToPresentMs.n, 0);
});

test("coalesced requests can share a presentation and incomplete requests stay uncounted", () => {
  assert.deepEqual(nextCaptureMs([10, 13, 15, 19, 23], [8, 15, 20]), stats([5, 2, 0, 1]));
});

test("ordinary page trials launch no workers and a mismatched pressure host skips gestures", async () => {
  let attempts = 0;
  const gestures = async () => ++attempts;
  assert.deepEqual(await withPagePressure(undefined, gestures), { done: 1 });
  await assert.rejects(withPagePressure("", gestures), /hostname/);
  assert.equal(attempts, 1);
});

function framePhase(name) {
  const inputs = Array(name === "typing" ? 20 : 1).fill(13);
  const frames = Array(Math.max(2, inputs.length)).fill(5);
  return { drawMs: stats(frames), submitMs: stats(frames.map(x => x + 5)), inputToSubmitMs: stats(inputs), missed120HzSlots: 2 };
}

function trialResult(app) {
  const phases = Object.fromEntries(["hover", "sidebar", "switch", "typing", "resize", "coldSwipe", "warmSwipe", "newTab", "commandBar", "collapse", "expand"].map(name => [name, framePhase(name)]));
  return { app, phases, switches: Array(8).fill(12) };
}

test("pressure pairs alternate order and judge swipe latency, draw work and typing separately", () => {
  const rounds = Array.from({ length: 4 }, (_, i) => {
    const a = trialResult("old"), b = trialResult("new");
    b.phases.warmSwipe.drawMs.p95++;
    b.phases.warmSwipe.submitMs.p95--;
    b.phases.typing.missed120HzSlots++;
    b.phases.newTab.inputToSubmitMs.p95++;
    b.switches[0] = 40;
    return i % 2 ? [b, a] : [a, b];
  });
  const verdict = pressureVerdict(["old", "new"], rounds);
  assert.equal(verdict.pass, false);
  assert.deepEqual(verdict.rows.filter(r => r.regression).map(r => r.metric).sort(),
    ["newTab.inputP95Ms", "swipe.switchMaxMs", "typing.missed120HzSlots", "warmSwipe.drawP95Ms"]);
  assert.equal(verdict.rows.find(r => r.metric === "warmSwipe.drawP95Ms").n, 4);
});

test("fast surviving inputs cannot hide a typing stall omitted by the trace cap", () => {
  const rounds = [[trialResult("old"), trialResult("new")], [trialResult("new"), trialResult("old")]];
  rounds[0][1].phases.typing.inputToSubmitMs = stats(Array(19).fill(1));
  assert.throws(() => pressureVerdict(["old", "new"], rounds), /incomplete typing input/);
});

test("pressure comparisons reject incomplete arms, missing draws, missed switches and bad counters", () => {
  const valid = [[trialResult("old"), trialResult("new")], [trialResult("new"), trialResult("old")]];
  const verdict = rounds => pressureVerdict(["old", "new"], rounds);
  assert.equal(verdict(valid).pass, true);
  for (const edit of [
    r => r.pop(), r => r[0].pop(), r => r[1].reverse(), r => r[0][0].switches.pop(),
    r => r[0][0].switches[0] = null, r => delete r[0][0].phases.hover,
    r => r[0][0].phases.sidebar.drawMs = stats([]), r => r[0][0].phases.resize.submitMs.p95 = NaN,
    r => r[0][0].phases.commandBar.inputToSubmitMs = stats([]),
    r => r[0][0].phases.expand.inputToSubmitMs = stats([1, 2]),
    r => r[0][0].phases.typing.missed120HzSlots = -1, r => r[0][0].phases.coldSwipe.drawMs.n--,
  ]) {
    const rounds = structuredClone(valid);
    edit(rounds);
    assert.throws(() => verdict(rounds));
  }
});

test("pressure swipes use five isolated profiles with offline folders and reject each missed landing", async () => {
  const { profiles, tabs, live } = swipeSeed(20);
  assert.equal(profiles.length, 5);
  assert.equal(tabs.length, 20);
  for (const p of profiles) {
    assert.equal(tabs.filter(t => t.profileId === p.id).length, 4);
    const folder = Object.values(live.folders).find(f => f.profileId === p.id);
    assert.ok(live.items[folder.id].length);
    assert.deepEqual(folder.sources, ["notion"]);
    assert.deepEqual(live.accounts, {});
  }
  const run = async miss => {
    let n = 0, index = 0;
    const phases = [];
    const ctl = { must: async (method, args) => {
      if (method === "windows") return [{ kind: "normal", profile: profiles[index].id }];
      assert.equal(method, "input");
      if (n++ !== miss) index -= Math.sign(args.actions[1].dx);
    } };
    await swipeLaps(ctl, async (name, count, interval, step) => {
      phases.push(name);
      for (let i = 0; i < count; i++) await step(i);
    }, async () => {});
    return { n, index, phases };
  };
  assert.deepEqual(await run(-1), { n: 8, index: 0, phases: ["coldSwipe", "warmSwipe"] });
  for (let i = 0; i < 8; i++) await assert.rejects(run(i), /swipe/);
});

test("switch times come from the five-profile scratch session across log rotation", t => {
  const root = mkdtempSync(join(tmpdir(), "pressure-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const dir = join(root, "Telemetry", "local");
  mkdirSync(dir, { recursive: true });
  const line = (profiles, ms, sent = false) => JSON.stringify({
    kind: "event", sent, event: "profile_switched", properties: { profiles, switch_ms: ms, via: "other" },
  });
  writeFileSync(join(dir, "one.jsonl"), [line(5, 14), line(2, 99), line(5, 80, true), "{}"].join("\n"));
  writeFileSync(join(dir, "two.jsonl"), line(5, 12));
  assert.deepEqual(switchTimes(root).sort(), [12, 14]);
});

test("the paired driver isolates the swipe trace and preserves the order of both arms", async () => {
  const calls = [];
  const verdict = await runPressureRatchet(["old", "new"], 2, 20, async (app, sample, tabs, recorder, mode) => {
    calls.push([app, mode]);
    assert.equal(tabs, 20);
    const trial = trialResult(app);
    for (const key of Object.keys(trial.phases)) {
      if (["coldSwipe", "warmSwipe", "newTab", "collapse", "expand"].includes(key) !== (mode === "swipes")) delete trial.phases[key];
    }
    if (mode === "ui") delete trial.switches;
    return trial;
  });
  assert.equal(verdict.pass, true);
  assert.deepEqual(calls, ["old", "new", "new", "old"].flatMap(app => [[app, "ui"], [app, "swipes"]]));
});
