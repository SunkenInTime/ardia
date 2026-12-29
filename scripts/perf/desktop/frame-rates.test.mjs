import assert from "node:assert/strict";
import { test } from "node:test";
import { browserBusyMs, midpoint, percentile, scrollLatency } from "./frame-rates.mjs";

const latency = (id, ts, ms, type, toCompositorMs) => [
  { ph: "b", pid: 7, cat: "cc,benchmark,input", id2: { local: id }, name: "EventLatency", ts, args: { event_latency: { event_type: type } } },
  ...(toCompositorMs === undefined
    ? []
    : [
        { ph: "b", pid: 7, cat: "cc,benchmark,input", id2: { local: id }, name: "GenerationToRendererCompositor", ts },
        { ph: "e", pid: 7, cat: "cc,benchmark,input", id2: { local: id }, name: "GenerationToRendererCompositor", ts: ts + toCompositorMs * 1000 },
      ]),
  { ph: "e", pid: 7, cat: "cc,benchmark,input", id2: { local: id }, name: "EventLatency", ts: ts + ms * 1000 },
];

test("scroll latency takes scroll updates inside the window and their time to the compositor", () => {
  const events = [
    ...latency("0x1", 1000, 20, "GESTURE_SCROLL_UPDATE", 4),
    ...latency("0x2", 2000, 30, "INERTIAL_GESTURE_SCROLL_UPDATE", 6),
    ...latency("0x3", 3000, 90, "FIRST_GESTURE_SCROLL_UPDATE", 50),
    ...latency("0x4", 4000, 500, "MOUSE_PRESSED", 1),
    ...latency("0x5", 99000, 700, "GESTURE_SCROLL_UPDATE", 1),
  ];
  assert.deepEqual(scrollLatency(events, 0, 10000), { latencyN: 3, latencyMs: 30, latencyP95Ms: 90, toCompositorMs: 6, toCompositorP95Ms: 50 });
});

test("scroll latency is empty without scroll updates", () => {
  assert.deepEqual(scrollLatency(latency("0x1", 1000, 20, "KEY_PRESSED", 1), 0, 10000), {
    latencyN: 0,
    latencyMs: null,
    latencyP95Ms: null,
    toCompositorMs: null,
    toCompositorP95Ms: null,
  });
});

test("the browser main thread's busy time sums its tasks inside the window", () => {
  const events = [
    { ph: "M", name: "thread_name", pid: 1, tid: 2, args: { name: "CrBrowserMain" } },
    { ph: "X", name: "ThreadControllerImpl::RunTask", pid: 1, tid: 2, ts: 100, dur: 4000 },
    { ph: "X", name: "ThreadControllerImpl::RunTask", pid: 1, tid: 2, ts: 9000, dur: 3000 },
    { ph: "X", name: "ThreadControllerImpl::RunTask", pid: 1, tid: 3, ts: 200, dur: 9000 },
    { ph: "X", name: "ThreadControllerImpl::RunTask", pid: 1, tid: 2, ts: 50000, dur: 9000 },
  ];
  assert.equal(browserBusyMs(events, 0, 10000), 5);
  assert.equal(browserBusyMs([], 0, 10000), null);
});

test("the browser main thread's busy time counts only the part of each task inside the window", () => {
  const thread = { ph: "M", name: "thread_name", pid: 1, tid: 2, args: { name: "CrBrowserMain" } };
  const task = (ts, dur) => ({ ph: "X", name: "ThreadControllerImpl::RunTask", pid: 1, tid: 2, ts, dur });
  assert.equal(browserBusyMs([thread, task(-3000, 5000)], 0, 10000), 2);
  assert.equal(browserBusyMs([thread, task(8000, 6000)], 0, 10000), 2);
  assert.equal(browserBusyMs([thread, task(-5000, 20000)], 0, 10000), 10);
  assert.equal(browserBusyMs([thread, task(-9000, 4000), task(12000, 4000)], 0, 10000), 0);
});

test("the median averages the two middle samples of an even count and takes the middle one of an odd count", () => {
  assert.equal(midpoint([]), null);
  assert.equal(midpoint([7]), 7);
  assert.equal(midpoint([30, 10, 20]), 20);
  assert.equal(midpoint([40, 10, 30, 20]), 25);
  assert.equal(midpoint([1, 2]), 1.5);
  assert.equal(midpoint([0.11, 0.14]), 0.1);
});

test("the 95th percentile still picks a recorded sample", () => {
  assert.equal(percentile([], 95), null);
  assert.equal(percentile([5], 95), 5);
  assert.equal(percentile(Array.from({ length: 20 }, (_, i) => i + 1), 95), 20);
  assert.equal(percentile([3, 1, 2, 4], 95), 4);
});

test("scroll latency's median of an even count is the mean of its middle two", () => {
  const span = (id, ts, ms) => [
    { ph: "b", pid: 7, cat: "cc", id2: { local: id }, name: "EventLatency", ts, args: { event_latency: { event_type: "GESTURE_SCROLL_UPDATE" } } },
    { ph: "e", pid: 7, cat: "cc", id2: { local: id }, name: "EventLatency", ts: ts + ms * 1000 },
  ];
  const events = [...span("0x1", 1000, 20), ...span("0x2", 2000, 30), ...span("0x3", 3000, 40), ...span("0x4", 4000, 90)];
  assert.equal(scrollLatency(events, 0, 10000).latencyMs, 35);
});
