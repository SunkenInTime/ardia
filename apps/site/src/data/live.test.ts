import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { registerHooks, stripTypeScriptTypes } from "node:module";
import { test } from "node:test";
import { runInNewContext } from "node:vm";
import type { Scene } from "./live/types";

registerHooks({
  load: (url, context, next) =>
    url.endsWith(".png?inline")
      ? { format: "module", shortCircuit: true, source: `export default ${JSON.stringify(url)};` }
      : next(url, context),
});
const live = await import("./live/index.ts");

const folder = new URL("../content/release-notes/", import.meta.url);
const versions = readdirSync(folder)
  .filter((file) => /^\d.*\.md$/.test(file))
  .map((file) => file.slice(0, -3));
const livePages = versions.filter(live.hasLiveNotes);

const notesOf = (version: string) => ({
  intro: "",
  sections: readFileSync(new URL(`${version}.md`, folder), "utf8")
    .split(/^## /m)
    .slice(1)
    .map((section) => ({
      name: section.slice(0, section.indexOf("\n")).trim(),
      slug: "",
      html: "",
      items: [...section.matchAll(/^- (.*(?:\n {2}.*)*)/gm)].map(([, item]) => item!.replace(/\s*\n\s*/g, " ").replace(/^\*\*(.*?)\*\*/, "<strong>$1</strong>")),
    })),
});

const moves = ({ steps, props }: Partial<Scene>) => !!steps?.after?.length || !!steps?.during?.length || !!props?.some(({ when }) => when);

test("every live page moves from its first stop on", () => {
  assert.ok(livePages.length);
  for (const version of livePages) {
    const [first] = live.liveStops(version, notesOf(version));
    assert.ok(first && moves(first.scene), `${version}: the first stop of its live page stands still`);
    for (const scene of live.SCENES[version]!) assert.ok(moves(scene), `${version}: "${scene.points?.[0]}" stands still`);
  }
});

test("every scene shows notes the release really has", (t) => {
  const warn = t.mock.method(console, "warn", () => {});
  for (const [version, scenes] of Object.entries(live.SCENES)) {
    assert.ok(versions.includes(version), `${version} has scenes but no notes`);
    live.liveStops(version, notesOf(version));
    for (const { points, title } of scenes) {
      assert.ok(points?.length, `${version}: a scene names no note`);
      assert.ok(points.length === 1 || title, `${version}: "${points[0]}" groups notes without a title`);
    }
  }
  assert.deepEqual(warn.mock.calls.map(({ arguments: [message] }) => message), []);
});

test("a release without scenes has no live page, and its old address leads to the notes", () => {
  assert.equal(live.hasLiveNotes("99.0.0"), false);
  for (const version of ["0.2.53-nightly.6", "0.2.53-nightly.10", "0.2.53", "99.0.0"]) assert.equal(live.hasLiveAddress(version), true);
  assert.equal(live.hasLiveAddress("0.2.52"), false);
  const page = readFileSync(new URL("../pages/release-notes/live/[version].astro", import.meta.url), "utf8");
  assert.match(page, /if \(!hasLiveNotes\(release\.version\)\) return Astro\.redirect\(`\$\{base\}\/\$\{releasePath\(release\.version\)\}`, 301\);/);
});

const SIDEBAR = 256;
const FRAME = 9;
const length = (css: string, whole: number): number =>
  Function(`"use strict"; const { min, max } = Math; const clamp = (low, value, high) => max(low, min(value, high)); return ${css
    .replace(/calc/g, "")
    .replace(/([\d.]+)%/g, (_, percent) => String((Number(percent) / 100) * whole))
    .replace(/([\d.]+)px/g, "$1")}`)();

test("every placed panel lies inside one page at the wide and the narrow size of the demo", () => {
  for (const [version, scenes] of Object.entries(live.SCENES)) {
    for (const { points, props, steps } of scenes) {
      const split = [...(steps?.before ?? []), ...(steps?.after ?? [])].some((step) => step.do === "split");
      for (const { kind, at, when } of props ?? []) {
        if (kind !== "panel" || !at) continue;
        for (const whole of [620, 1200]) {
          const width = length(at.width ?? "min(560px, 100% - 296px)", whole);
          const right: number = at.right ? whole - length(at.right, whole) : length(at.left ?? "calc(50% + 124px)", whole) + width / 2;
          const left: number = right - width;
          const middle = (SIDEBAR + whole - FRAME) / 2;
          const where: string = `${version}: "${points?.[0]}" ${when} at ${whole}: ${left} to ${right}`;
          assert.ok(left >= SIDEBAR && right <= whole - FRAME, `${where} leaves the page`);
          if (split) assert.ok(right <= middle || left >= middle, `${where} covers both pages`);
        }
      }
    }
  }
});

test("the live reel waits 420 ms for normal motion and settles immediately on Reduce Motion", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const source = readFileSync(new URL("../scripts/liveReel.ts", import.meta.url), "utf8");
  const script = stripTypeScriptTypes(source.replace(/^import .* from "\.\/features\/spring";/m, ""));
  for (const initiallyReduced of [false, true]) {
    const motion = Object.assign(new EventTarget(), { matches: initiallyReduced });
    const attributes = new Set<string>();
    const camera = { jump: t.mock.fn(), to: t.mock.fn() };
    const events = new EventTarget();
    const scrolls: ScrollToOptions[] = [];
    const shots = [
      { camera: { zoom: 2 }, spots: [{ left: "5px" }, { left: "6px" }] },
      { camera: { zoom: 3 }, spots: [{ left: "20px" }, { left: "21px" }] },
    ];
    const spotAttributes = new Set<string>();
    const spotStyles = new Map<string, string>();
    const spot = {
      toggleAttribute: (name: string, on: boolean) => on ? spotAttributes.add(name) : spotAttributes.delete(name),
      style: { setProperty: (name: string, value: string) => spotStyles.set(name, value) },
      getBoundingClientRect() {},
    };
    const spotlight = () => spotAttributes.has("data-on") ? spotStyles.get("left") : undefined;
    const position = () => scrolls.at(-1)?.top ?? 0;
    const reel = {
      offsetHeight: 3000, clientWidth: 1200, clientHeight: 800,
      textContent: JSON.stringify(shots), dataset: {}, style: { setProperty() {} },
      querySelector: (selector: string) => selector === "[data-spot]" ? spot : reel,
      querySelectorAll: (selector: string) => selector === "[data-stop]" ? [reel, reel] : [],
      getBoundingClientRect: () => ({ top: -position() }),
      toggleAttribute() {},
      setAttribute: (name: string) => attributes.add(name),
      removeAttribute: (name: string) => attributes.delete(name),
    };
    const { read, go } = runInNewContext(`${script}\n({ read, go })`, {
      document: reel, innerHeight: 1000, window: { setTimeout, onscrollend: null }, clearTimeout,
      get scrollY() { return position(); }, scrollTo: (target: ScrollToOptions) => scrolls.push(target),
      matchMedia: () => motion, calm: () => motion.matches, springs: () => camera,
      addEventListener: events.addEventListener.bind(events), ResizeObserver: class { observe() {} },
    });
    const arriving = () => attributes.has("data-arriving");
    assert.equal(arriving(), !initiallyReduced);
    assert.equal(spotlight(), initiallyReduced ? "5px" : undefined);
    t.mock.timers.tick(419);
    assert.equal(arriving(), !initiallyReduced);
    assert.equal(spotlight(), initiallyReduced ? "5px" : undefined);
    t.mock.timers.tick(1);
    assert.equal(arriving(), false);
    assert.equal(spotlight(), "5px");
    go(1, 0.12);
    assert.equal(scrolls[0]?.behavior, initiallyReduced ? "instant" : "smooth");
    read();
    assert.equal(arriving(), !initiallyReduced);
    assert.equal(spotlight(), initiallyReduced ? "20px" : "5px");
    if (initiallyReduced) continue;
    const jumps = camera.jump.mock.callCount();
    motion.matches = true;
    motion.dispatchEvent(new Event("change"));
    assert.equal(camera.jump.mock.callCount(), jumps + 1);
    assert.equal(scrolls[1]?.behavior, "instant");
    assert.equal(scrolls[1]?.top, scrolls[0]?.top);
    assert.equal(arriving(), false);
    assert.equal(spotlight(), "20px");
    t.mock.timers.tick(100);
    motion.matches = false;
    motion.dispatchEvent(new Event("change"));
    go(0, 0.12);
    events.dispatchEvent(new Event("scrollend"));
    read();
    t.mock.timers.tick(419);
    assert.equal(arriving(), true);
    assert.equal(spotlight(), "20px");
    t.mock.timers.tick(1);
    assert.equal(arriving(), false);
    assert.equal(spotlight(), "5px");
    motion.matches = true;
    motion.dispatchEvent(new Event("change"));
    assert.equal(scrolls.length, 3);
  }
});
