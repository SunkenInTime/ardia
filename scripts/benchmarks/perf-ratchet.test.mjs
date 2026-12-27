import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { checkPolicy, evaluate, scoreCapture } from "./perf-ratchet.mjs";
import { browserRssMb } from "./desktop/vitals/session.mjs";
import { report } from "./desktop/vitals/report.mjs";

const path = "scripts/benchmarks/perf-ratchet.json";
const policy = JSON.parse(readFileSync(new URL("./perf-ratchet.json", import.meta.url)));
const strict = { ...policy, ceilings: Object.fromEntries(Object.keys(policy.ceilings).map((key) => [key, 0])), justifications: {} };

test("the checked-in policy cannot weaken a PR base threshold without a fresh reason", () => {
  let previous;
  if (process.env.GITHUB_EVENT_NAME === "pull_request") {
    const git = (...args) => execFileSync("git", args, { encoding: "utf8", cwd: new URL("../../", import.meta.url) });
    if (git("ls-tree", "HEAD^1", "--", path)) previous = JSON.parse(git("show", `HEAD^1:${path}`));
  }
  if (previous) previous.ceilings = { ...strict.ceilings, ...previous.ceilings };
  checkPolicy(policy, previous);
  checkPolicy(policy);
});

test("browser RSS uses resident bytes from the root PID alone on both platforms", () => {
  const children = [{ pid: 2, resident: 70e6 }];
  for (const field of ["resident", "vmRSS"]) {
    assert.equal(browserRssMb([...children, { pid: 1, [field]: 123e6, footprint: 45e6 }], 1), 123);
  }
  assert.equal(browserRssMb(children, 1), null);
  assert.equal(browserRssMb([{ pid: 1, footprint: 45e6 }], 1), null);
});

function run(edit = () => {}) {
  const browsers = { control: {}, candidate: {} };
  const samples = [];
  for (let round = 0; round < 5; round++) {
    for (const name of Object.keys(browsers)) {
      const load = [0, 75, 15, 230, 19][round];
      const sample = {
        name, round, warnings: [],
        metrics: { speedometer31: 48 + load, windowOnScreen: 235 + load, tabSwitchShown: 9 + load,
          browserRssMb: 186 + load, idleWakeupsPerSec: 3 + load, idleCpuPct: 0.5 + load,
          newTabFcp: 45 + load, linkClickFcp: 300 + load },
        switches: Array(8).fill(9 + load),
        frames: { frameHz: 120.48, frames: 200, droppedFrames: 0, worstGapMs: 10 + load },
        idle: { processes: 8, matched: 8 },
        memory: { afterClose: { valid: true, totalMB: 300 + load }, twentyTabs: { processes: 8, totalMB: 750 + load } },
      };
      if (name === "candidate") edit(sample);
      samples.push(sample);
    }
  }
  return report(browsers, samples.reverse(), { rounds: 5, web: true });
}

test("each isolated loss survives shared load spikes and shuffled input, and improves in reverse", () => {
  const changes = {
    speedometer31: (s) => s.metrics.speedometer31--,
    coldLaunchMs: (s) => s.metrics.windowOnScreen++,
    tabSwitchMs: (s) => s.metrics.tabSwitchShown++,
    browserRssMb: (s) => s.metrics.browserRssMb++,
    idleWakeupsPerSec: (s) => s.metrics.idleWakeupsPerSec++,
    newTabFcpMs: (s) => s.metrics.newTabFcp++,
    linkClickFcpMs: (s) => s.metrics.linkClickFcp++,
    slowestTabSwitchMs: (s) => s.switches[2]++,
    idleCpuPct: (s) => s.metrics.idleCpuPct++,
    twentyTabsMiB: (s) => s.memory.twentyTabs.totalMB++,
    afterCloseMiB: (s) => s.memory.afterClose.totalMB++,
    worstGapMs: (s) => s.frames.worstGapMs++,
    frameDrop120HzPct: (s) => Object.assign(s.frames, { frames: 198, droppedFrames: 2 }),
  };
  for (const [key, edit] of Object.entries(changes)) {
    const input = run(edit);
    const verdict = evaluate(input, strict);
    assert.equal(verdict.pass, false);
    const losses = verdict.rows.filter((row) => row.regression);
    assert.deepEqual(losses.map((row) => row.metric), [key]);
    assert.deepEqual(losses[0].ci95, key === "speedometer31" ? [-1, -1] : [1, 1]);
    input.browsers = { candidate: {}, control: {} };
    assert.equal(evaluate(input, strict).pass, true);
  }
});

test("the full interval must clear the ceiling, including when its lower bound equals the ceiling", () => {
  const noisy = run((s) => s.metrics.windowOnScreen += [-5, -2, 3, 5, 8][s.round]);
  const one = evaluate(noisy, strict);
  assert.equal(one.pass, true);
  assert.deepEqual(evaluate({ ...noisy, samples: noisy.samples.reverse() }, strict), one);
  const allowed = structuredClone(strict);
  allowed.ceilings.coldLaunchMs = 1;
  allowed.justifications.coldLaunchMs = "Clock resolution changed by one millisecond";
  const input = run((s) => s.metrics.windowOnScreen += s.round + 1);
  assert.equal(evaluate(input, allowed).pass, true);
  assert.equal(evaluate(input, strict).pass, false);
});

test("reject missing, malformed, unmatched and wrong-cadence measurements before bootstrapping", () => {
  const input = run();
  for (const mutate of [
    (r) => r.samples.pop(), (r) => r.samples[0].round = 1, (r) => r.valid = false,
    (r) => r.samples[0].metrics.browserRssMb = null, (r) => r.samples[0].metrics.speedometer31 = NaN,
    (r) => r.samples[0].metrics.windowOnScreen = -1, (r) => r.samples[0].idle.matched--,
    (r) => r.samples[0].metrics.idleCpuPct = NaN, (r) => r.samples[0].memory.twentyTabs.totalMB = 0,
    (r) => r.samples[0].memory.afterClose.totalMB = null, (r) => r.samples[0].frames.worstGapMs = -1,
    (r) => r.samples[0].switches.pop(), (r) => r.samples[0].switches[2] = null,
    (r) => r.samples[0].metrics.newTabFcp = null, (r) => r.samples[0].metrics.linkClickFcp = -2,
    (r) => r.samples[0].frames.frameHz = 60, (r) => r.samples[0].frames.droppedFrames = -1,
    (r) => r.samples[0].memory.afterClose.valid = false, (r) => r.samples[0].error = "timeout",
    (r) => { r.options.rounds = 1; r.samples = r.samples.slice(-2); },
  ]) {
    const bad = structuredClone(input);
    mutate(bad);
    assert.throws(() => evaluate(bad, strict));
  }
});

test("justifications belong to one metric and cannot be reused, thresholds cannot disappear", () => {
  for (const key of Object.keys(strict.ceilings)) {
    const next = structuredClone(strict);
    next.ceilings[key]++;
    assert.throws(() => checkPolicy(next, strict), /justification/);
    next.justifications[key] = "  ";
    assert.throws(() => checkPolicy(next, strict), /justification/);
    next.justifications[key] = "Accepted one unit for the new sampling method";
    checkPolicy(next, strict);
    checkPolicy(strict, next);
    const another = structuredClone(next);
    another.ceilings[key]++;
    assert.throws(() => checkPolicy(another, next), /justification/);
    next.ceilings[key] = Infinity;
    assert.throws(() => checkPolicy(next, strict), /ceiling/);
    delete next.ceilings[key];
    assert.throws(() => checkPolicy(next, strict), /ceilings/);
  }
});

test("the benchmark and replay CLIs fail closed", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "perf-ratchet-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const file = join(dir, "vitals.json");
  writeFileSync(join(dir, "index.html"), "");
  const cli = (...args) => spawnSync(process.execPath, args, { cwd: import.meta.dirname, encoding: "utf8" });
  const invalid = cli("desktop/vitals.mjs", "--ratchet", "--dry-run", "--browser", "ardia=/missing");
  assert.match(invalid.stderr, /two browsers/);
  const dry = cli("desktop/vitals.mjs", "--ratchet", "--dry-run", "--suite", dir,
    "--browser", "ardia-control=/missing", "--browser", "ardia-next=/missing-next");
  assert.equal(dry.status, 0, dry.stderr);
  assert.equal(JSON.parse(dry.stdout).options.web, true);
  assert.match(cli("perf-ratchet.mjs", "--help").stdout, /Usage: .*perf-ratchet\.mjs/);
  assert.equal(cli("perf-ratchet.mjs").status, 64);
  for (const [input, status] of [[run(), 0], [run((s) => s.metrics.browserRssMb += 1000), 1], [{}, 2]]) {
    writeFileSync(file, JSON.stringify(input));
    const r = cli("perf-ratchet.mjs", file);
    assert.equal(r.status, status, r.stderr);
    if (status !== 2) assert.deepEqual(JSON.parse(r.stdout), evaluate(input));
  }
});

test("Linux footprint fallback uses the same counter for every arm and round at a checkpoint", () => {
  const input = run();
  for (const s of input.samples) {
    const m = s.memory.twentyTabs;
    Object.assign(m, { memorySource: "Pss", rss: { totalMB: 1500 }, totalMB: s.name === "control" ? 500 : 600 });
  }
  assert.deepEqual(evaluate(input).rows.filter(r => r.regression).map(r => r.metric), ["twentyTabsMiB"]);
  Object.assign(input.samples[0].memory.twentyTabs, { memorySource: "VmRSS", totalMB: 1500 });
  assert.equal(evaluate(input).pass, true);
  delete input.samples[1].memory.twentyTabs.rss;
  assert.throws(() => evaluate(input), /twentyTabsMiB/);
});

test("a scoring error leaves a valid capture replayable without the unavailable power metric", () => {
  const input = run();
  input.options.power = true;
  const saved = JSON.parse(JSON.stringify(scoreCapture(input)));
  assert.equal(saved.valid, true);
  assert.equal(saved.ratchet, undefined);
  assert.match(saved.ratchetError, /powerMw/);
  assert.ok(saved.warnings.includes(saved.ratchetError));
  assert.throws(() => evaluate(saved), /powerMw/);
  saved.options.power = false;
  assert.equal(evaluate(saved).pass, true);
  assert.equal(scoreCapture(run()).ratchet.pass, true);
});

test("power is judged when requested, and missing billed energy cannot pass", () => {
  const input = run();
  assert.ok(!evaluate(input).rows.some(r => r.metric === "powerMw"));
  input.options.power = true;
  assert.throws(() => evaluate(input), /powerMw/);
  for (const s of input.samples) s.metrics.powerMw = s.name === "control" ? 11 : 12;
  assert.deepEqual(evaluate(input).rows.filter(r => r.regression).map(r => r.metric), ["powerMw"]);
});
