import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

test("reducing motion during the installer reveal, glide or drop finishes one download and preserves the reset", async (t) => {
  const media = Object.assign(new EventTarget(), { matches: false });
  const motion = (reduce: boolean) => {
    media.matches = reduce;
    media.dispatchEvent(new Event("change"));
  };
  let downloads = 0;
  const app = Object.assign(new EventTarget(), { style: { opacity: "" }, setPointerCapture() {} });
  const attrs = new Set<string>();
  const root = {
    clientWidth: 660,
    querySelector: () => app,
    querySelectorAll: () => [{ style: {} }],
    closest: () => ({ querySelector: () => ({ click: () => downloads++ }) }),
    hasAttribute: attrs.has.bind(attrs),
    setAttribute: attrs.add.bind(attrs),
    removeAttribute: attrs.delete.bind(attrs),
    toggleAttribute: (name: string, yes: boolean) => yes ? attrs.add(name) : attrs.delete(name),
  };
  let reveal: () => void;
  Object.assign(globalThis, {
    document: { querySelectorAll: () => [root] },
    matchMedia: () => media,
    requestAnimationFrame: () => 1,
    IntersectionObserver: class {
      constructor(callback: (entries: { isIntersecting: boolean }[]) => void) {
        reveal = () => callback([{ isIntersecting: true }]);
      }
      observe() {}
      disconnect() {}
    },
  });
  await import("./installer.ts");
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const tick = async (ms: number) => {
    t.mock.timers.tick(ms);
    await Promise.resolve();
  };
  assert.ok(attrs.has("data-undrawn"));
  motion(true);
  assert.ok(!attrs.has("data-undrawn"));
  motion(false);
  reveal!();
  assert.ok(!attrs.has("data-drawn"));

  for (const phase of ["glide", "drop", "normal", "reduced"]) {
    motion(phase === "reduced");
    const start = downloads;
    for (const type of ["pointerdown", "pointerup"]) {
      app.dispatchEvent(Object.assign(new Event(type), { isPrimary: true, button: 0, pointerId: 1, clientX: 0, clientY: 0 }));
    }
    if (phase === "drop" || phase === "normal") {
      await tick(340);
      assert.ok(attrs.has("data-over"));
      assert.equal(downloads, start);
    }
    if (phase === "normal") await tick(260);
    else if (phase !== "reduced") motion(true);
    await tick(0);
    assert.equal(downloads, start + 1, phase);
    motion(true);
    assert.equal(app.style.opacity, "0.000");
    await tick(1099);
    assert.ok(attrs.has("data-carrying"));
    await tick(1);
    assert.ok(!attrs.has("data-carrying"));
    assert.equal(downloads, start + 1);
  }

  const css = readFileSync(new URL("../components/Installer.astro", import.meta.url), "utf8");
  assert.match(css, /@media \(prefers-reduced-motion: reduce\)\s*\{\s*\.ghost,\s*\.flap\s*\{\s*transition: none;/);
  const still = css.replace(/@media \(prefers-reduced-motion: no-preference\) \{[\s\S]*?\n  \}/g, "");
  assert.doesNotMatch(still, /animation:|\[data-undrawn\]/);
});
