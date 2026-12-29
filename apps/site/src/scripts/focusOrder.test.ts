import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import { test } from "node:test";

const src = new URL("../", import.meta.url);
const read = (path: string) => readFileSync(new URL(path, src), "utf8");

test("a segmented highlight follows a second click but stops for keyboard or static display", () => {
  const script = /<script>([\s\S]*?)<\/script>/.exec(read("components/SegmentedControl.astro"))?.[1];
  assert.ok(script);
  const mount = new Function("document", "matchMedia", "getComputedStyle", stripTypeScriptTypes(script));
  const option = (left: number) => ({ getBoundingClientRect: () => ({ left, right: left + 20 }) });
  const liveClip = "inset(0px 30px 0px 10px round 11px)";
  for (const interrupt of ["prefers-reduced-motion: reduce", "forced-colors: active", "change", "keyboard", "finish"]) {
    const media = Object.assign(new EventTarget(), { matches: false });
    let sliding = false;
    let checked = option(0);
    let focusVisible = false;
    const slides: { clipPath: string[]; cancel(): void; onfinish?(): void; playState: string }[] = [];
    const highlight = {
      getBoundingClientRect: () => ({ left: 0, right: 60 }),
      animate({ clipPath }: { clipPath: string[] }) {
        const slide = { clipPath, playState: "running", cancel() { this.playState = "idle"; } };
        slides.push(slide);
        return slide;
      },
    };
    const group = Object.assign(new EventTarget(), {
      querySelector: (selector: string) => selector === ".highlight" ? highlight : checked,
      closest: () => checked,
      matches: (selector: string) => selector === ":focus-visible" && focusVisible,
      toggleAttribute: () => { sliding = true; },
      removeAttribute: () => { sliding = false; },
    });
    mount(
      { querySelectorAll: (selector: string) => selector === ".segments.expanding" ? [] : [group] },
      (query: string) => query.includes(`(${interrupt})`) ? media : new EventTarget(),
      () => ({ clipPath: liveClip }),
    );
    for (const left of [20, 40]) {
      group.dispatchEvent(new Event("pointerdown"));
      checked = option(left);
      group.dispatchEvent(new Event("change"));
    }
    slides[0].onfinish?.();
    assert.equal(sliding, true);
    assert.deepEqual(slides.map(s => s.playState), ["idle", "running"]);
    assert.deepEqual(slides[1].clipPath, [liveClip, "inset(0 0px 0 40px round var(--segment-radius))"]);
    if (interrupt === "finish") slides[1].onfinish?.();
    else if (interrupt === "change" || interrupt === "keyboard") {
      if (interrupt === "keyboard") {
        group.dispatchEvent(new Event("pointerdown"));
        focusVisible = true;
      }
      checked = option(20);
      group.dispatchEvent(new Event("change"));
    } else {
      media.matches = true;
      media.dispatchEvent(new Event("change"));
    }
    assert.equal(sliding, false, interrupt);
    assert.equal(slides[1].playState, "idle", interrupt);
  }
});

test("Downloads moves the visitor's platform to the front of the list itself", () => {
  const page = read("pages/downloads.astro");
  const list = page.slice(page.indexOf('<ul class="platforms"'), page.indexOf('id="platforms-end"'));
  const script = /<\/ul>\s*<script is:inline>([\s\S]*?)<\/script>/.exec(list)?.[1];
  assert.ok(script, "the reorder script runs before the first paint is released at #platforms-end");
  const published = [...list.matchAll(/data-platform="(\w+)"/g)].flatMap(match => match[1] ?? []);
  assert.deepEqual(published, ["mac", "windows", "linux", "ios", "android"]);
  const orderFor = (os: string) => {
    const cards = [...published];
    new Function("document", script)({
      documentElement: { dataset: { os } },
      querySelector: () => ({
        querySelector: (selector: string) => cards.find(card => selector === `[data-platform="${card}"]`) ?? null,
        prepend: (card: string) => cards.unshift(...cards.splice(cards.indexOf(card), 1)),
      }),
    });
    return cards;
  };
  for (const os of published) assert.deepEqual(orderFor(os), [os, ...published.filter(card => card !== os)]);
  for (const os of ["chromeos", "other"]) assert.deepEqual(orderFor(os), published);
});

test("CSS never shows controls in a different order than Tab and screen readers reach them", () => {
  const reordered = readdirSync(src, { recursive: true, encoding: "utf8" })
    .filter(path => /\.(astro|css)$/.test(path))
    .flatMap(path =>
      [...read(path).matchAll(/(?<![-\w])(?:order\s*:\s*(?!0\s*[;}])[^;}]+|flex-(?:direction|flow)\s*:[^;}]*-reverse)/g)].map(
        match => `${path.replaceAll("\\", "/")} ${match[0]}`,
      ),
    );
  assert.deepEqual(reordered, ["pages/release-notes/[version].astro order: 3"]);
});
