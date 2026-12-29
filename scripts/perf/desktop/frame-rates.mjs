import { median } from "./median.mjs";

export const DRAW = "ProxyImpl::ScheduledActionDraw";
export const MAIN = "ProxyMain::BeginMainFrame";
const ACTIVATE = "ProxyImpl::DidActivateSyncTreeOnImplThread";

export const rate = (ts) => (ts.length > 1 ? +((1000 * (ts.length - 1)) / (ts.at(-1) - ts[0])).toFixed(1) : null);
export const intervals = (ts) => ts.slice(1).map((t, i) => t - ts[i]);

export const eventTimes = (events, pid, name, t0, t1, phases = ["X", "B"]) =>
  events.filter((e) => e.pid === pid && e.name === name && e.ts >= t0 && e.ts <= t1 && phases.includes(e.ph)).map((e) => e.ts / 1000).sort((a, b) => a - b);

export function frameRates(events, pid, t0, t1, refreshMs) {
  const draws = eventTimes(events, pid, DRAW, t0, t1);
  const mains = eventTimes(events, pid, MAIN, t0, t1);
  const activations = eventTimes(events, pid, ACTIVATE, t0, t1, ["X", "B", "I"]);
  let stale = 0;
  for (let i = 1, a = 0; i < draws.length; i++) {
    let fresh = false;
    for (; a < activations.length && activations[a] <= draws[i]; a++) if (activations[a] > draws[i - 1]) fresh = true;
    if (!fresh) stale++;
  }
  return {
    mains: mains.length,
    draws: draws.length,
    mainHz: rate(mains),
    drawHz: rate(draws),
    drawsLate: intervals(draws).filter((g) => g > refreshMs * 1.5).length,
    stalePct: draws.length > 1 ? Math.round((100 * stale) / (draws.length - 1)) : null,
  };
}

export function scrollDrawFailure(rows, expected, floor) {
  const moving = rows.filter((r) =>
    !r.error && Number.isFinite(r.dy) && r.dy > 0 && Number.isFinite(r.drawHz) && r.drawHz > 0
  );
  if (rows.length !== expected || moving.length !== expected) {
    return `expected ${expected} moving samples with draw rates, received ${moving.length} valid out of ${rows.length}`;
  }
  const hz = median(moving.map((row) => row.drawHz));
  return hz < floor ? `${hz} Hz is below ${floor.toFixed(1)} Hz` : null;
}

const SCROLL_UPDATES = new Set(["GESTURE_SCROLL_UPDATE", "FIRST_GESTURE_SCROLL_UPDATE", "INERTIAL_GESTURE_SCROLL_UPDATE"]);
const TO_COMPOSITOR = "GenerationToRendererCompositor";
const tenths = (value) => +value.toFixed(1);

export function midpoint(values) {
  if (!values.length) return null;
  const sorted = [...values].sort((a, b) => a - b);
  const half = sorted.length >> 1;
  return tenths(sorted.length % 2 ? sorted[half] : (sorted[half - 1] + sorted[half]) / 2);
}

export function percentile(values, p) {
  if (!values.length) return null;
  const sorted = [...values].sort((a, b) => a - b);
  return tenths(sorted[Math.min(sorted.length - 1, Math.floor((p / 100) * sorted.length))]);
}

export function scrollLatency(events, t0, t1) {
  const open = new Map();
  const spans = new Map();
  const keyOf = (e) => `${e.pid}:${e.cat}:${e.id2?.local ?? e.id2?.global ?? e.id}`;
  for (const e of [...events].filter((e) => e.ph === "b" || e.ph === "e").sort((a, b) => a.ts - b.ts)) {
    const key = `${keyOf(e)}:${e.name}`;
    if (e.ph === "b") open.set(key, e);
    else if (open.has(key)) {
      const begin = open.get(key);
      open.delete(key);
      const group = spans.get(keyOf(e)) ?? {};
      group[e.name] = { ts: begin.ts, ms: (e.ts - begin.ts) / 1000, type: begin.args?.event_latency?.event_type ?? e.args?.event_latency?.event_type };
      spans.set(keyOf(e), group);
    }
  }
  const total = [];
  const toCompositor = [];
  for (const group of spans.values()) {
    const latency = group.EventLatency;
    if (!latency || !SCROLL_UPDATES.has(latency.type) || latency.ts < t0 || latency.ts > t1) continue;
    total.push(latency.ms);
    if (group[TO_COMPOSITOR]) toCompositor.push(group[TO_COMPOSITOR].ms);
  }
  return {
    latencyN: total.length,
    latencyMs: midpoint(total),
    latencyP95Ms: percentile(total, 95),
    toCompositorMs: midpoint(toCompositor),
    toCompositorP95Ms: percentile(toCompositor, 95),
  };
}

export function browserBusyMs(events, t0, t1) {
  const main = events.find((e) => e.ph === "M" && e.name === "thread_name" && e.args?.name === "CrBrowserMain");
  if (!main) return null;
  const busy = events
    .filter((e) => e.pid === main.pid && e.tid === main.tid && e.ph === "X" && e.name === "ThreadControllerImpl::RunTask")
    .reduce((sum, e) => sum + Math.max(0, Math.min(e.ts + (e.dur ?? 0), t1) - Math.max(e.ts, t0)), 0);
  return Math.round(busy / 1000);
}
