import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

const source = readFileSync(new URL("../src/main/java/com/ardia/browser/TouchScrollers.kt", import.meta.url), "utf8");
const script = source.split('"""')[1].replaceAll("$MESSAGE_PREFIX", "touchScroller:").replaceAll("$INNER_SCROLL_PREFIX", "innerScroll:").replaceAll("$TOUCH_KEPT_PREFIX", "touchKept:");

const plain = { touchAction: "auto", overflowX: "visible", overflowY: "visible", overscrollBehaviorY: "auto", direction: "ltr" };

function page(...styles) {
  const [html, body, ...inside] = styles.map(({ scrollTop = 0, ...style }) => ({
    nodeType: 1, scrollTop, scrollLeft: 0, scrollWidth: 400, clientWidth: 400, style: { ...plain, ...style },
  }));
  const line = [html, body, ...inside];
  line.forEach((node, index) => Object.assign(node, { parentElement: line[index - 1] ?? null, getRootNode: () => document }));
  const document = { documentElement: html, body, scrollingElement: html, addEventListener() {} };
  const sent = [];
  const timers = [];
  const listeners = {};
  const window = { addEventListener: (name, listener) => { listeners[name] = listener; }, setTimeout: run => timers.push(run) };
  window.top = window;
  vm.runInNewContext(script, { window, document, ardiaPage: { postMessage: message => sent.push(message) }, getComputedStyle: node => node.style, WeakMap, WeakSet });
  const touched = line.at(-1);
  return (name, prevented = false, fingers = 1) => {
    const event = { touches: Array(fingers).fill({}), target: touched, composedPath: () => [touched], defaultPrevented: false };
    listeners[name](event);
    event.defaultPrevented = prevented;
    for (const run of timers.splice(0)) run();
    return sent.splice(0);
  };
}

function keepsPull(...styles) {
  const sent = page(...styles)("touchstart");
  assert.equal(sent.length, 1);
  assert.match(sent[0], /^touchScroller:00[01]$/);
  return sent[0].endsWith("1");
}

const scroller = { overflowY: "auto" };

test("a page that says nothing about touches can be pulled to refresh", () => {
  assert.equal(keepsPull({}, {}), false);
  assert.equal(keepsPull({}, {}, {}, {}), false);
  assert.equal(keepsPull({}, {}, scroller, {}), false);
});

test("a page whose touch-action rules out dragging down keeps the drag", () => {
  for (const touchAction of ["none", "pan-x", "pan-down", "pinch-zoom", "pan-x pan-down pinch-zoom"]) {
    assert.equal(keepsPull({}, { touchAction }, {}), true, `body ${touchAction}`);
    assert.equal(keepsPull({ touchAction }, {}, {}), true, `html ${touchAction}`);
    assert.equal(keepsPull({}, {}, { touchAction }), true, `element ${touchAction}`);
  }
  for (const touchAction of ["auto", "manipulation", "pan-y", "pan-up", "pan-x pan-y"]) {
    assert.equal(keepsPull({}, { touchAction }, { touchAction }), false, touchAction);
  }
});

test("a scroller inside such a page can still be pulled, as in Chrome", () => {
  assert.equal(keepsPull({}, { touchAction: "none" }, scroller, {}), false);
  assert.equal(keepsPull({}, {}, scroller, { touchAction: "none" }), true);
});

test("overscroll-behavior on the page or on the scroller under the finger keeps the drag", () => {
  for (const overscrollBehaviorY of ["none", "contain"]) {
    assert.equal(keepsPull({ overscrollBehaviorY }, {}, {}), true);
    assert.equal(keepsPull({}, { overscrollBehaviorY }, {}), true);
    assert.equal(keepsPull({}, {}, { ...scroller, overscrollBehaviorY }, {}), true);
    assert.equal(keepsPull({}, {}, { overscrollBehaviorY }, {}), false);
  }
});

test("a scroller that isn't at its top keeps the drag", () => {
  assert.equal(keepsPull({}, {}, { ...scroller, scrollTop: 40 }, {}), true);
});

test("the first move of each touch tells whether the page cancelled it, after every listener has run", () => {
  for (const [start, move, answer] of [[false, false, "0"], [true, false, "1"], [false, true, "1"]]) {
    const send = page({}, {});
    for (let touch = 0; touch < 2; touch++) {
      send("touchstart", start);
      assert.deepEqual(send("touchmove", move), [`touchKept:${answer}`], `start ${start}, move ${move}`);
      assert.deepEqual(send("touchmove", !move), []);
    }
  }
});

test("a second finger leaves the answer out", () => {
  const send = page({}, {});
  send("touchstart");
  assert.deepEqual(send("touchstart", false, 2), []);
  assert.deepEqual(send("touchmove", false, 2), []);
});
