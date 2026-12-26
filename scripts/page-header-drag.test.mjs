import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const source = readFileSync(fileURLToPath(new URL("../crates/ardia-app/assets/page-header-drag.js", import.meta.url)), "utf8");

const element = (tagName, { role = null, style = {}, text = null, editable = false } = {}, parentElement = null) => ({
  tagName,
  parentElement,
  isContentEditable: editable,
  style: { touchAction: "auto", cursor: "auto", userSelect: "auto", ...style },
  getAttribute: (name) => (name === "role" ? role : null),
  matches: (selector) => [tagName.toLowerCase(), ...(role ? ["[role]"] : [])].some((name) => selector.split(",").some((part) => part.trim() === name)),
  childNodes: text ? [{ nodeType: 3, textContent: "Title", rect: text }] : [],
});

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
  return vm.runInNewContext(code, { window, document, innerWidth: 1200, innerHeight: 800, getComputedStyle: (el) => el.style, Node: { TEXT_NODE: 3 } }) !== null;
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

const lets = (path, { x = 500, clientWidth = 1000 } = {}) => {
  const root = { box: { left: 0, right: 1000 }, heard: {} };
  const body = { box: { left: 0, right: 1000 }, heard: {}, parentElement: root };
  Object.assign(root, { clientWidth });
  let node = root;
  for (const step of path) {
    if (step.root) Object.assign(root, step.root);
    else if (step.body) node = Object.assign(body, step.body);
    else node = { box: { left: 0, right: 1000 }, heard: {}, ...step, parentElement: node };
  }
  for (const element of [root, body, node]) for (let at = element; at; at = at.parentElement) at.getBoundingClientRect ??= () => at.box;
  return vm.runInNewContext(listeners.replace("__HIT__", "hit"), {
    hit: path.length ? [node, x, 10] : null,
    document: { documentElement: root, body },
    getComputedStyle: (element) => ({ display: element.display ?? "block" }),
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
