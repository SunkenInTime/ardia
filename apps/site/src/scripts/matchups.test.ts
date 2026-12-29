import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");
const component = read("../components/agent-bench/Matchups.astro");
const entrance = stripTypeScriptTypes(component.split("<script>")[1].split("</script>")[0].replace(/import .*?;/, ""));
const tactile = stripTypeScriptTypes(read("tactile.ts").replace("export {};", ""));

function fixture(reduce = false) {
  const motion = Object.assign(new EventTarget(), { matches: reduce });
  const frames = new Map<number, FrameRequestCallback>();
  let id = 0;
  let now = 0;
  let waiting = false;
  let resize = () => {};
  let enter = () => {};
  const bounds = () => ({ left: 0, top: 0, width: 10, height: 10, bottom: 10 });
  const piece = () => ({ getBoundingClientRect: bounds, style: { scale: "", translate: "", rotate: "" } });
  const bar = piece(), dot = piece(), ring = piece();
  const count = { dataset: { count: "17" }, textContent: "17" };
  const nodes = new Map<string, unknown[]>([[".pips i", [bar]], [".dots i", [dot]], [".ring", [ring]], ["[data-count]", [count]]]);
  const card = Object.assign(new EventTarget(), {
    getBoundingClientRect: bounds, querySelectorAll: (s: string) => nodes.get(s),
    hasAttribute: () => waiting, setAttribute: () => { waiting = true; }, removeAttribute: () => { waiting = false; },
  });
  const env = {
    document: { querySelectorAll: () => [card], querySelector: () => ({ style: { setProperty() {}, removeProperty() {} } }) },
    matchMedia: () => motion, performance: { now: () => now },
    requestAnimationFrame: (cb: FrameRequestCallback) => { frames.set(++id, cb); return id; },
    cancelAnimationFrame: (key: number) => frames.delete(key),
    ResizeObserver: class {
      constructor(cb: () => void) { resize = cb; }
      observe() {}
    },
    IntersectionObserver: class {
      constructor(cb: (entries: unknown[]) => void) { enter = () => cb([{ target: card, isIntersecting: true }]); }
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  };
  runInNewContext(tactile, { ...env });
  runInNewContext(entrance, { ...env });
  return {
    bar, dot, ring, count, frames, resize, enter, waiting: () => waiting,
    motion(matches: boolean) { motion.matches = matches; motion.dispatchEvent(new Event("change")); },
    point(type: string) { card.dispatchEvent(Object.assign(new Event(type), { clientX: 6, clientY: 5 })); },
    tick() {
      now += 16;
      for (const [key, cb] of [...frames]) if (frames.delete(key)) cb(now);
    },
  };
}

test("Reduce Motion finishes waiting and playing matchups without replaying a queued intersection", () => {
  for (const entered of [false, true]) {
    const f = fixture();
    assert.ok(f.waiting());
    if (entered) {
      f.enter();
      f.tick();
      assert.equal(f.count.textContent, "1");
    }
    f.motion(true);
    assert.equal(f.waiting(), false);
    assert.equal(f.count.textContent, "17");
    f.motion(false);
    f.enter();
    assert.equal(f.frames.size, 0);
  }
  assert.match(component, /@media \(prefers-reduced-motion: reduce\)\s*\{\s*\.pips \.on::after,\s*\.dots i,\s*\.ring \.on\s*\{\s*transition: none;/);
});

test("Reduce Motion clears active and settled hover or press styles across resize", () => {
  for (const type of ["pointermove", "pointerdown"]) for (const settled of [false, true]) for (const resized of [false, true]) {
    const f = fixture(true);
    f.motion(false);
    f.point(type);
    f.tick();
    if (settled) for (let i = 0; i < 120 && f.frames.size; i++) f.tick();
    assert.equal(f.frames.size, settled ? 0 : 1);
    assert.ok(f.bar.style.scale && f.dot.style.translate && f.ring.style.rotate && f.ring.style.scale);
    if (resized) f.resize();
    f.motion(true);
    f.point("pointermove");
    assert.equal(f.frames.size, 0);
    assert.deepEqual([f.bar.style.scale, f.dot.style.translate, f.ring.style.rotate, f.ring.style.scale], ["", "", "", ""]);
    f.motion(false);
    f.point("pointermove");
    f.tick();
    assert.ok(Number(f.bar.style.scale.split(" ")[1]) > 1);
  }
});
