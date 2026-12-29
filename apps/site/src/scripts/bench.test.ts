import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const source = readFileSync(new URL("../components/Bench.astro", import.meta.url), "utf8");
const script = stripTypeScriptTypes(source.split("<script>")[1].split("</script>")[0]);

for (const phase of ["initial", "offscreen", "deferred", "counting", "normal"]) {
  test(`benchmark counter motion (${phase})`, () => {
    const media = Object.assign(new EventTarget(), { matches: phase === "initial" });
    const page = new EventTarget();
    const frames = new Map<number, FrameRequestCallback>();
    const figure = { dataset: { benchFrom: "1", benchValue: "6.2", benchDecimals: "1" }, textContent: "6.2" };
    const classes = new Set<string>();
    const card = {
      style: { setProperty() {} },
      classList: { add: (name: string) => classes.add(name) },
      querySelectorAll: () => [figure],
    };
    let timer: (() => void) | undefined;
    let intersect = () => {};
    let id = 0;
    runInNewContext(script, {
      document: { querySelector: () => ({ querySelectorAll: () => [card] }) },
      matchMedia: () => media,
      window: {
        IntersectionObserver: true,
        setTimeout(cb: () => void) {
          timer = cb;
          return 1;
        },
      },
      clearTimeout: () => { timer = undefined; },
      addEventListener: page.addEventListener.bind(page),
      removeEventListener: page.removeEventListener.bind(page),
      performance: { now: () => 0 },
      requestAnimationFrame(cb: FrameRequestCallback) {
        frames.set(++id, cb);
        return id;
      },
      cancelAnimationFrame: (key: number) => frames.delete(key),
      IntersectionObserver: class {
        constructor(cb: (entries: unknown[]) => void) {
          intersect = () => cb([{ target: card, isIntersecting: true }]);
        }
        observe() {}
        unobserve() {}
        disconnect() {}
      },
    });
    function advance(time: number) {
      for (const [key, step] of [...frames]) {
        frames.delete(key);
        step(time);
      }
    }

    assert.equal(classes.has("landed"), phase === "initial");
    if (phase === "deferred" || phase === "normal") page.dispatchEvent(new Event("scroll"));
    if (phase !== "offscreen") intersect();
    if (phase === "deferred" || phase === "normal") {
      assert.ok(timer);
      assert.equal(frames.size, 0);
      if (phase === "normal") {
        timer();
        timer = undefined;
      }
    }
    if (phase === "counting" || phase === "normal") {
      advance(240);
      assert.ok(Number(figure.textContent) > 1 && Number(figure.textContent) < 6.2);
    }
    if (phase === "normal") {
      advance(1000);
    } else {
      media.matches = true;
      media.dispatchEvent(new Event("change"));
      media.matches = false;
      media.dispatchEvent(new Event("change"));
      if (phase === "offscreen") intersect();
    }
    assert.ok(classes.has("landed"));
    assert.equal(timer, undefined);
    assert.equal(frames.size, 0);
    assert.equal(figure.textContent, "6.2");
  });
}
