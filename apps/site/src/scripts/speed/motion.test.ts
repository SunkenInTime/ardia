import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const listeners = new Set<() => void>();
const media = {
  matches: false,
  addEventListener(_: string, listener: () => void) {
    listeners.add(listener);
  },
};
function reduce(value: boolean) {
  media.matches = value;
  for (const update of listeners) update();
}

const intersections = new Map<unknown, (visible: boolean) => void>();
class Observer {
  notify: (entries: { isIntersecting: boolean; intersectionRatio: number }[]) => void;
  constructor(notify: Observer["notify"]) {
    this.notify = notify;
  }
  observe(node: unknown) {
    intersections.set(node, (visible) => this.notify([{ isIntersecting: visible, intersectionRatio: Number(visible) }]));
  }
  disconnect() {}
}

Object.assign(globalThis, { matchMedia: () => media, IntersectionObserver: Observer });
const { launches } = await import("./launch.ts");
const { drains } = await import("./drain.ts");
const { liveDies } = await import("./wakeups.ts");

test("reducing motion before reveal or during launch finishes the chart and preserves replay", () => {
  const timers = new Map<number, () => void>();
  Object.assign(globalThis, {
    window: {
      setTimeout(fire: () => void, delay: number) {
        timers.set(delay, fire);
        return delay;
      },
    },
    clearTimeout: (delay: number) => timers.delete(delay),
  });
  for (const phase of ["waiting", "scheduled", "bouncing"]) {
    listeners.clear();
    reduce(false);
    let bouncing = false;
    const attrs = new Set<string>();
    const display = {
      dataset: { opens: "450" },
      setAttribute: (key: string) => attrs.add(key),
      toggleAttribute: (key: string, on: boolean) => on ? attrs.add(key) : attrs.delete(key),
      hasAttribute: (key: string) => attrs.has(key),
      removeAttribute: (key: string) => attrs.delete(key),
      querySelector: () => ({
        animate() {
          bouncing = true;
          return { cancel: () => (bouncing = false) };
        },
      }),
    };
    const stick = { ...display };
    const root = { querySelectorAll: (selector: string) => [selector === "[data-display]" ? display : stick] };
    const { replay } = launches(root as unknown as HTMLElement);
    assert.equal(attrs.size, 2);
    if (phase !== "waiting") intersections.get(display)!(true);
    if (phase === "bouncing") timers.get(350)!();
    assert.equal(bouncing, phase === "bouncing");
    reduce(true);
    replay();
    assert.equal(attrs.size, 0);
    assert.equal(bouncing, false);
    assert.equal(timers.size, 0);
    reduce(false);
    if (phase === "waiting") intersections.get(display)!(true);
    assert.equal(timers.size, 0);
    replay();
    assert.deepEqual([...timers.keys()], [260, 710]);
    reduce(true);
  }
});

test("power and CPU charts run exactly one frame loop each only while visible with motion allowed", () => {
  const frames = new Set<number>();
  let id = 0;
  Object.assign(globalThis, {
    requestAnimationFrame() {
      frames.add(++id);
      return id;
    },
    cancelAnimationFrame: (frame: number) => frames.delete(frame),
    ResizeObserver: class { observe() {} },
  });
  for (const initiallyReduced of [false, true]) {
    listeners.clear();
    reduce(initiallyReduced);
    const canvas = { clientWidth: 0, getContext: () => ({}) };
    const style = { cssText: "--on:1", setProperty: () => (style.cssText = "--on:0") };
    const drain = { dataset: { rate: "10" }, querySelector: () => canvas };
    const die = { dataset: { rate: "10" }, querySelectorAll: () => [{ style }] };
    drains({ querySelectorAll: () => [drain] } as unknown as ParentNode);
    liveDies({ querySelectorAll: () => [die] } as unknown as ParentNode);
    for (const visible of [true, false, true]) {
      for (const node of [drain, die]) intersections.get(node)?.(visible);
      assert.equal(frames.size, visible && !initiallyReduced ? 2 : 0);
      for (const value of [!initiallyReduced, initiallyReduced]) {
        reduce(value);
        assert.equal(frames.size, visible && !value ? 2 : 0);
        if (value) assert.equal(style.cssText, "--on:1");
      }
    }
    reduce(true);
  }
});

test("opening windows and filling memory chips leave no delayed CSS transitions in reduced motion", () => {
  for (const [name, selectors] of [["Display", ".window, .page > *"], ["Stick", "i, i::before"]]) {
    const source = readFileSync(new URL(`../../components/speed/${name}.astro`, import.meta.url), "utf8");
    const rule = source.split("@media (prefers-reduced-motion: reduce)")[1];
    assert.ok(rule?.replace(/\s+/g, " ").includes(`${selectors} { transition: none; }`), name);
  }
});
