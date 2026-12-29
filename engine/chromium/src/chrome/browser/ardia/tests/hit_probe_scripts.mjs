import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const scriptIn = (file, name) => {
  const literals = new RegExp(`${name}\\[\\] =\\s*((?:"(?:\\\\.|[^"\\\\])*"\\s*)+);`).exec(readFileSync(new URL(`../${file}`, import.meta.url), "utf8"));
  return [...literals[1].matchAll(/"(?:\\.|[^"\\])*"/g)].map(([text]) => JSON.parse(text)).join("");
};

class Node {
  constructor(name, parentNode = null, nodeType = 1) {
    Object.assign(this, { name, parentNode, nodeType, ownerDocument: page });
  }
}
class ShadowRoot extends Node {}
class CSSPseudoElement {
  constructor(element) {
    this.element = element;
  }
}

let page = null;
page = new Node("page", null, 9);
const other = new Node("other", null, 9);
const body = new Node("body", page);
const button = new Node("button", body);
const icon = new Node("icon", button);
const veil = new Node("veil", body);
const host = new Node("host", body);
const root = new ShadowRoot("root", null, 11);
root.host = host;
const inner = new Node("inner", root);
const slotted = new Node("slotted", host);
slotted.assignedSlot = inner;
const away = new Node("away", other);
away.ownerDocument = other;

const build = (name) => new Function("Node", "ShadowRoot", "document", `return ${scriptIn("ac_cli_hit_probe_internal.h", name)}`)(Node, ShadowRoot, page);
const inside = build("kInside");
const path = build("kPath");
const names = (hit) => path.call(hit).map((node) => node.name);

for (const drawn of [button, icon]) {
  assert.equal(inside.call(button, new CSSPseudoElement(drawn)), true, `${drawn.name}'s pseudo-element is in the button`);
  assert.deepEqual(names(new CSSPseudoElement(drawn)), names(drawn));
}
assert.equal(inside.call(button, new CSSPseudoElement(veil)), false, "another element's pseudo-element covers the button");
assert.equal(inside.call(inner, new CSSPseudoElement(slotted)), true, "a slotted element's pseudo-element is in its slot");
assert.equal(inside.call(button, new CSSPseudoElement(null)), false);
assert.deepEqual(names(new CSSPseudoElement(null)), []);

assert.equal(inside.call(button, icon), true);
assert.equal(inside.call(button, veil), false);
assert.equal(inside.call(host, inner), true);
assert.equal(inside.call(away, icon), "other-frame");
assert.deepEqual(names(icon), ["icon", "button", "body"]);
assert.deepEqual(names(inner), ["inner", "host", "body"]);
console.log("hit probe scripts passed");
