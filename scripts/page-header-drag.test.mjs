import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const source = readFileSync(fileURLToPath(new URL("../crates/ardia-app/assets/page-header-drag.js", import.meta.url)), "utf8");

class FakeNode {
  static TEXT_NODE = 3;
  constructor(own) {
    this.own = own;
    this.style = own.style;
  }
  get parentElement() {
    return this.own.parentElement;
  }
  get childNodes() {
    return this.own.text ? [{ nodeType: 3, textContent: "Title", rect: this.own.text }] : [];
  }
}

class FakeElement extends FakeNode {
  get tagName() {
    return this.own.tagName;
  }
  getAttribute(name) {
    return name === "role" ? this.own.role : null;
  }
  matches(selector) {
    return [this.own.tagName.toLowerCase(), ...(this.own.role ? ["[role]"] : [])].some((name) => selector.split(",").some((part) => part.trim() === name));
  }
}

class FakeHTMLElement extends FakeElement {
  get isContentEditable() {
    return this.own.editable;
  }
}

const element = (tagName, { role = null, style = {}, text = null, editable = false } = {}, parentElement = null) =>
  new FakeHTMLElement({ tagName, role, text, editable, parentElement, style: { touchAction: "auto", cursor: "auto", userSelect: "auto", ...style } });

const drags = (hit, { html = {}, body = {}, scale = 1, anySite = false } = {}) => {
  const root = element("HTML", html);
  const page = element("BODY", body, root);
  let target = hit === "body" ? page : null;
  if (!target) {
    target = page;
    for (const [tag, options] of hit) target = element(tag, options, target);
  }
  const document = {
    documentElement: root,
    body: page,
    elementFromPoint: () => target,
    createRange: () => ({
      selectNodeContents(node) {
        this.node = node;
      },
      getClientRects() {
        return [this.node.rect];
      },
    }),
  };
  const window = { visualViewport: { scale, offsetLeft: 0, offsetTop: 0 } };
  const code = source.replace("__X__", "0.5").replace("__Y__", "0.01").replace("__ANY_SITE__", String(anySite));
  return vm.runInNewContext(code, { window, document, innerWidth: 1200, innerHeight: 800, getComputedStyle: (el) => el.style, Node: FakeNode, Element: FakeElement, HTMLElement: FakeHTMLElement }) !== null;
};

test("blank header space drags the window inside landmark roles and app roots, as on YouTube and GitHub", () => {
  assert.ok(drags([["DIV", {}], ["HEADER", { role: "banner" }], ["DIV", {}]]));
  assert.ok(drags([["YTD-APP", {}], ["DIV", { role: "banner" }], ["DIV", {}]]));
  assert.ok(drags([["NAV", { role: "navigation" }], ["DIV", { style: { touchAction: "manipulation" } }]]));
  assert.ok(drags([["DIV", {}]], { body: { style: { touchAction: "pan-x pan-y" } } }));
  assert.ok(drags("body"));
});

test("controls, widgets, custom gestures, editable text and words keep the press", () => {
  assert.ok(!drags([["BUTTON", {}], ["DIV", {}]]));
  assert.ok(!drags([["A", {}], ["DIV", {}]]));
  for (const role of ["button", "slider", "menuitem", "Slider"]) assert.ok(!drags([["DIV", { role }], ["DIV", {}]]), role);
  assert.ok(!drags([["DIV", { style: { touchAction: "none" } }], ["DIV", {}]]));
  assert.ok(!drags([["DIV", { style: { touchAction: "pan-x" } }]]));
  assert.ok(!drags([["DIV", {}]], { body: { style: { touchAction: "none" } } }));
  assert.ok(!drags([["DIV", { editable: true }], ["DIV", {}]]));
  assert.ok(!drags([["DIV", { style: { cursor: "pointer" } }]]));
  assert.ok(!drags([["DIV", { text: { left: 500, right: 700, top: 0, bottom: 30 } }]]));
  assert.ok(drags([["DIV", { text: { left: 0, right: 100, top: 0, bottom: 30 } }]]), "blank space beside the words");
  assert.ok(!drags([["DIV", {}]], { scale: 2 }), "a pinch-zoomed page");
});

const listeners = readFileSync(fileURLToPath(new URL("../crates/ardia-engine/src/page_drag_listeners.js", import.meta.url)), "utf8");

const lets = (path, { x = 500, y = 10, clientWidth = 1000, scrollHeight = 700, quirks = false } = {}) => {
  const root = { box: { left: 0, right: 1000 }, heard: {} };
  const body = { box: { left: 0, right: 1000 }, heard: {}, parentElement: root };
  Object.assign(root, { clientWidth, clientHeight: quirks ? scrollHeight : 700, scrollHeight: quirks ? 700 : scrollHeight });
  Object.assign(body, { scrollHeight });
  let node = root;
  for (const step of path) {
    if (step.root) Object.assign(root, step.root);
    else if (step.body) node = Object.assign(body, step.body);
    else node = { box: { left: 0, right: 1000 }, heard: {}, ...step, parentElement: node };
  }
  for (const element of [root, body, node]) for (let at = element; at; at = at.parentElement) at.getBoundingClientRect ??= () => at.box;
  return vm.runInNewContext(listeners.replace("__HIT__", "hit"), {
    hit: path.length ? [node, x, y] : null,
    innerWidth: 1000,
    innerHeight: 700,
    document: { documentElement: root, body, scrollingElement: quirks ? body : root },
    getComputedStyle: (element) => ({ display: "block", direction: "ltr", overflowX: "visible", overflowY: "visible", ...element.style }),
    getEventListeners: (element) => Object.fromEntries(element.heard.map?.((kind) => [kind, [{}]]) ?? []),
  });
};
const part = { box: { left: 100, right: 300 } };

test("a part of the page that listens for the mouse keeps the press, while page-wide listeners don't", () => {
  assert.equal(lets([]), false, "the page check already said no");
  assert.equal(lets([{ body: {} }, {}]), true);
  for (const kind of ["click", "mousedown", "pointerdown", "pointermove", "dragstart"]) {
    assert.equal(lets([{ body: {} }, { heard: [kind] }]), false, `${kind} on the pressed element`);
    assert.equal(lets([{ body: {} }, { ...part, heard: [kind] }, {}]), false, `${kind} on a narrow parent`);
    assert.equal(lets([{ body: {} }, { heard: [kind] }, {}]), true, `${kind} on a full-width parent`);
    assert.equal(lets([{ body: { heard: [kind] } }, {}]), true, `${kind} on the body`);
  }
  assert.equal(lets([{ body: { heard: ["click"] } }]), true, "a click listener on the pressed body");
  assert.equal(lets([{ body: { heard: ["pointerdown"] } }]), false, "a press listener on the pressed body");
  assert.equal(lets([{ body: {} }, { heard: ["keydown"] }]), true);
});

test("a web component and the page's own scrollbar keep the press", () => {
  assert.equal(lets([{ body: {} }, { shadowRoot: {} }]), false);
  assert.equal(lets([{ body: {} }, { ...part, shadowRoot: {} }, {}]), false);
  assert.equal(lets([{ body: {} }, {}], { x: 990, clientWidth: 985 }), false);
});

test("a scrollbar that floats over the page or a panel in it keeps the press", () => {
  assert.equal(lets([{ body: {} }, {}], { x: 990, scrollHeight: 4000 }), false, "the page's own scrollbar");
  assert.equal(lets([{ body: {} }, {}], { x: 990, scrollHeight: 4000, quirks: true }), false, "without a doctype, where the page's height isn't the window's");
  assert.equal(lets([{ body: {} }, {}], { x: 980, scrollHeight: 4000 }), true, "beside it");
  assert.equal(lets([{ body: {} }, {}], { x: 990 }), true, "a page with nothing to scroll");
  assert.equal(lets([{ root: { style: { overflowY: "hidden" } } }, { body: {} }, {}], { x: 990, scrollHeight: 4000 }), true, "a page that can't scroll");
  assert.equal(lets([{ root: { style: { scrollbarWidth: "none" } } }, { body: {} }, {}], { x: 990, scrollHeight: 4000 }), true, "a page that hides its scrollbar");
  const panel = { clientHeight: 700, scrollHeight: 4000, box: { left: 0, right: 1000, bottom: 700 } };
  for (const overflowY of ["auto", "scroll"]) assert.equal(lets([{ body: {} }, { ...panel, style: { overflowY } }, {}], { x: 990 }), false, overflowY);
  assert.equal(lets([{ body: {} }, { ...panel, style: { overflowY: "hidden" } }, {}], { x: 990 }), true);
  const rightToLeft = { ...panel, style: { overflowY: "auto", direction: "rtl" } };
  assert.equal(lets([{ body: {} }, rightToLeft, {}], { x: 5 }), false, "on the left where text runs right to left");
  const wide = { clientWidth: 1000, scrollWidth: 3000, box: { left: 0, right: 1000, bottom: 40 }, style: { overflowX: "auto" } };
  assert.equal(lets([{ body: {} }, wide, {}], { y: 30 }), false, "a scrollbar along the bottom of a strip");
  assert.equal(lets([{ body: {} }, wide, {}], { y: 10 }), true);
  assert.equal(lets([{ body: {} }, { ...wide, style: { overflowX: "auto", scrollbarWidth: "none" } }, {}], { y: 30 }), true, "a strip that hides its scrollbar");
});

test("a component that may hide its own controls keeps the press, while blank space inside one doesn't", () => {
  assert.equal(lets([{ body: {} }, { localName: "x-bar" }]), false);
  assert.equal(lets([{ body: {} }, { localName: "ytd-app" }, { localName: "div" }]), true);
});
