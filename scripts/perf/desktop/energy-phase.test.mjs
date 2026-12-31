import assert from "node:assert/strict";
import { mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { testFolder } from "../../lib/test-folder.mjs";
import { readyForGpui } from "./driver.mjs";
import { energyRun, energyTiming, ownEnergyCounter, probeEnergyCounter } from "./energy-phase.mjs";
import { GATE_ROWS, QUICK_GATE_ROWS, gateVerdict, notMeasured, unmeasuredPower, verdictTable } from "./gate-verdict.mjs";
import { ENERGY_ROW_NAMES, summary } from "./native-summary.mjs";

const BUSY_NS = 200e6;
const BENCH_CLIENT = { key: "code:feedbeef:/opt/bin/node", path: "/opt/bin/node" };
const POWER_LABELS = ["idle power, visible window", "video power"];
const POWER_NAMES = Object.values(ENERGY_ROW_NAMES);

async function probe(readings) {
  let reads = 0;
  let slept = 0;
  const found = await probeEnergyCounter({ work: () => {}, sleep: async (ms) => void (slept += ms), read: () => readings[Math.min(reads++, readings.length - 1)] });
  return { found, reads, slept };
}

test("one counted nanojoule proves the counter, even after readings of zero", async () => {
  assert.deepEqual(await probe([{ energyNj: 1, cpuNs: BUSY_NS }]), { found: "present", reads: 1, slept: 100 });
  const late = [0, 0, 0, 0, 7].map((energyNj) => ({ energyNj, cpuNs: BUSY_NS }));
  assert.equal((await probe(late)).found, "present");
});

test("the counter is absent only when a busy process reads zero every time, within a second", async () => {
  const { found, reads, slept } = await probe([{ energyNj: 0, cpuNs: BUSY_NS }]);
  assert.equal(found, "absent");
  assert.equal(reads, 5);
  assert.ok(slept <= 1000);
});

test("a failed, incomplete or idle reading never counts as an absent counter", async () => {
  const zero = { energyNj: 0, cpuNs: BUSY_NS };
  for (const bad of [null, {}, { cpuNs: BUSY_NS }, { energyNj: 0 }, { energyNj: 0, cpuNs: 1000 }, { energyNj: NaN, cpuNs: BUSY_NS }])
    assert.equal((await probe([zero, bad, zero])).found, "unknown", JSON.stringify(bad));
});

test("the probe reads its own process through the rounds' rusage reader", async () => {
  const calls = [];
  const reader = (out) => ({ sleep: async () => {}, acperf: (...args) => (calls.push(args), { code: 0, out }) });
  assert.equal(await ownEnergyCounter(reader(JSON.stringify({ energyNj: 12, cpuNs: BUSY_NS }))), "present");
  assert.deepEqual(calls, [["rusage", String(process.pid)]]);
  assert.equal(await ownEnergyCounter(reader(JSON.stringify({ energyNj: 0, cpuNs: BUSY_NS }))), "absent");
  assert.equal(await ownEnergyCounter(reader("")), "unknown");
});

const FULL_WINDOWS = { "energy-idle": "60", "energy-video": "30" };

async function runPhase(energyCounter, milliwatts, options = FULL_WINDOWS) {
  const root = testFolder("energy-phase-");
  let now = 0;
  const waits = [];
  const windows = [];
  const sleep = async (ms) => void (now += ms);
  class Instance {
    constructor(side) {
      this.gpui = side.gpui;
      this.pid = 1;
      this.ctl = { must: async () => ({ frames: { main: { frames: now / 1000 } } }) };
      this.cdp = { find: async () => ({}), send: async () => ({ result: { value: true } }) };
    }
    async launch() {}
    async done() {}
    async pageState(page, timeout) {
      waits.push(page);
      if (page === "id=seed") return { fcp: 1 };
      now += timeout;
      return null;
    }
  }
  const side = { tag: "", gpui: true, results: { meta: { energyCounter }, launch: [], session: [], windows: [], energy: [] } };
  const ctx = {
    Instance, sleep, energyCounter,
    freshDir: (_, name) => {
      const dir = join(root, name);
      mkdirSync(dir, { recursive: true });
      return dir;
    },
    acperf: () => ({ out: '{"asleep":false,"locked":false}' }),
    readyForGpui: (dir) => readyForGpui(dir, BENCH_CLIENT),
    log: () => {},
    base: () => "http://127.0.0.1:1",
    opt: { "video-file": "video.mp4", ...options },
    ops: { tabIds: async () => [["v", "http://127.0.0.1:1/video?id=video"]], switchTo: async () => {} },
    usage: () => now,
    usageDelta: (from, to) => {
      windows.push((to - from) / 1000);
      return { total: { cpu: 14, wakeups: 230, milliwatts }, kinds: { browser: { cpu: 0.5, wakeups: 3 } } };
    },
  };
  await energyRun(ctx, side, 0);
  return { results: side.results, seconds: now / 1000, waits, windows };
}

const verdict = (results, rows) => {
  const raw = Array.from({ length: 2 }, () => ({ control: results, candidate: results }));
  const pooled = raw.map((r) => ({ control: summary(r.control), candidate: summary(r.candidate) }));
  return gateVerdict(pooled, { rows: rows.filter(([label]) => POWER_LABELS.includes(label)), reported: false, unmeasured: unmeasuredPower(raw) });
};

const liveRows = (results) => summary(results).filter((r) => r.name.startsWith("energy:") && !POWER_NAMES.includes(r.name));

for (const counter of ["present", "unknown"]) {
  test(`a host whose energy counter is ${counter} runs the full energy round and has its power judged`, async () => {
    const { results, seconds, waits, windows } = await runPhase(counter, 100);
    assert.deepEqual(waits, ["id=seed", "id=e1", "id=e2"]);
    assert.deepEqual(windows, [60, 30]);
    assert.equal(seconds, 175);
    for (const rows of [QUICK_GATE_ROWS, GATE_ROWS]) {
      const v = verdict(results, rows);
      assert.deepEqual(v.problems, []);
      assert.ok(v.rows.every((r) => !r.missing));
    }
  });
}

test("a host without an energy counter drops only the page waits and keeps every CPU, wakeups and frames sample", async () => {
  const without = await runPhase("absent", NaN);
  assert.deepEqual(without.waits, ["id=seed"]);
  assert.deepEqual(without.windows, [60, 30]);
  assert.equal(without.seconds, 115);
  const live = liveRows(without.results);
  assert.deepEqual(live, liveRows((await runPhase("present", 100)).results));
  assert.equal(live.length, 7);
  assert.ok(live.every((r) => r.values.length === 1));
});

test("a quick round without an energy counter measures the same rows over shorter windows", async () => {
  const quick = await runPhase("absent", NaN, { quick: true });
  assert.deepEqual(quick.windows, [10, 10]);
  assert.equal(quick.seconds, 35);
  const full = await runPhase("absent", NaN, {});
  assert.deepEqual(full.windows, [60, 30]);
  assert.equal(full.seconds, 115);
  assert.deepEqual(liveRows(quick.results), liveRows(full.results));
  assert.deepEqual((await runPhase("absent", NaN, { quick: true, "energy-idle": "40", "energy-video": "20" })).windows, [40, 20]);
});

test("only a quick round whose counter is surely absent is shortened: judged power and the stable gate keep full windows", () => {
  const full = { settleMs: 20_000, idleSecs: 60, videoSecs: 30 };
  for (const energyCounter of ["present", "unknown", undefined]) assert.deepEqual(energyTiming({ quick: true, energyCounter }), full);
  for (const energyCounter of ["present", "unknown", "absent"]) assert.deepEqual(energyTiming({ quick: undefined, energyCounter }), full);
  const stable = readFileSync(new URL("./stable-gate.sh", import.meta.url), "utf8");
  assert.doesNotMatch(stable, /--quick\b|--quick-idle|--energy-(idle|video)|GATE_STILL_SECONDS=|RUNNER_ENVIRONMENT/);
});

test("a host without an energy counter says so in both power rows; a nightly stays valid and a stable gate doesn't", async () => {
  const { results } = await runPhase("absent", NaN);
  const quick = verdict(results, QUICK_GATE_ROWS);
  assert.deepEqual(quick.problems, []);
  assert.deepEqual(quick.fails, []);
  const table = verdictTable(quick, ["control", "candidate"], "limit");
  for (const label of POWER_LABELS) assert.ok(table.includes(`| ${label} | — | — | — | — | — | **NOT MEASURED**: no hardware energy counter |`), table);
  assert.equal(notMeasured(quick), `, but NOT MEASURED: ${POWER_LABELS.join(", ")}`);
  assert.match(verdict(results, GATE_ROWS).problems.join(), /no hardware energy counter/);
});

test("power that was measured is judged even when the probe found no counter", async () => {
  const { results } = await runPhase("absent", 100);
  assert.deepEqual(unmeasuredPower([{ control: results, candidate: results }]), Object.fromEntries(POWER_NAMES.map((name) => [name, ""])));
  assert.ok(verdict(results, GATE_ROWS).rows.every((r) => !r.missing));
});

test("native-bench probes once before the energy rounds and records the result on both sides", () => {
  const bench = readFileSync(new URL("./native-bench.mjs", import.meta.url), "utf8");
  assert.equal(bench.match(/ownEnergyCounter\(\{/g).length, 1);
  assert.match(bench, /const energyCtx = \{[^}]*\breadyForGpui\b[^}]*\};/);
  assert.match(bench, /await ownEnergyCounter\([^\n]*\n\s*for \(const side of sides\) side\.results\.meta\.energyCounter = energyCounter;[\s\S]*interleaved\(\+opt\.runs, \(side, i\) => energyRun\(energyCtx, side, i\)\)/);
});
