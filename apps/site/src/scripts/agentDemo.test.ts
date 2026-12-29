import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

test("reduced motion keeps the completed trip on scroll and agent selection, but allows Replay", async (t) => {
  const reduced = Object.assign(new EventTarget(), { matches: true });
  const replay = new EventTarget();
  const pick = Object.assign(new EventTarget(), { dataset: { agentPick: "codex" }, setAttribute() {} });
  const stage = { getBoundingClientRect: () => ({ top: 0, bottom: 400 }) };
  const controls = new Map<string, object>([["[data-agent-start]", stage], ["[data-agent-replay]", replay]]);
  const done = { beats: "100 100", state: "done", step: "3", reached: "1 2 3" };
  const root = {
    dataset: { ...done },
    querySelector: (selector: string) => controls.get(selector) ?? new EventTarget(),
    querySelectorAll: () => [],
    toggleAttribute() {},
    removeAttribute() {},
  };
  type Observer = (entries: { isIntersecting: boolean }[]) => void;
  const observers = new Map<object, Observer>();
  const timers = new Map<number, () => void>();
  let id = 0;
  const globals = {
    matchMedia: () => reduced,
    innerHeight: 800,
    document: Object.assign(new EventTarget(), {
      querySelectorAll: (selector: string) => selector === "[data-agent-demo]" ? [root] : [pick],
    }),
    IntersectionObserver: function (callback: Observer) {
      return { observe: (target: object) => observers.set(target, callback) };
    },
    window: {
      setTimeout(fn: () => void) {
        timers.set(++id, fn);
        return id;
      },
      clearTimeout: (key: number) => timers.delete(key),
    },
  };
  Object.assign(globalThis, globals);
  t.after(() => {
    for (const key of Object.keys(globals)) Reflect.deleteProperty(globalThis, key);
  });
  await import("./agentDemo.ts");
  assert.deepEqual(root.dataset, done);
  for (const target of [root, stage]) observers.get(target)!([{ isIntersecting: true }]);
  assert.equal(timers.size, 0);
  pick.dispatchEvent(new Event("click"));
  assert.deepEqual(root.dataset, done);
  assert.equal(timers.size, 0);
  replay.dispatchEvent(new Event("click"));
  assert.equal(root.dataset.state, "running");
  assert.equal(timers.size, 1);
  const next = timers.get(id)!;
  timers.delete(id);
  next();
  assert.equal(root.dataset.step, "2");
  reduced.matches = false;
  reduced.dispatchEvent(new Event("change"));
  assert.equal(timers.size, 1);
  reduced.matches = true;
  reduced.dispatchEvent(new Event("change"));
  assert.deepEqual(root.dataset, done);
  assert.equal(timers.size, 0);
});

test("the agent demo only schedules transitions with motion enabled", () => {
  const source = readFileSync(new URL("../components/agents/AgentDemo.astro", import.meta.url), "utf8");
  const style = source.split("<style>")[1].split("</style>")[0];
  const ungated = style.replace(/@media \(prefers-reduced-motion: no-preference\) \{[^]*?\n  \}/g, "");
  assert.doesNotMatch(ungated, /transition:\s*(?!none\b)\w/);
  assert.match(style, /@media \(prefers-reduced-motion: reduce\)\s*\{[^}]*transition:\s*none/);
});
