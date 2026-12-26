import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import vm from "node:vm";

const WORLD = readFileSync(new URL("../crates/ardia-webkit/assets/webkit/world.js", import.meta.url), "utf8");
const START = '  let hovered = "";\n';
const END = '\n  let sentIcons = "";';

function page() {
  const from = WORLD.indexOf(START);
  const to = WORLD.indexOf(END, from);
  assert.ok(from > 0 && to > from, "world.js notes the hovered link in one block");
  const listeners = {};
  const posted = [];
  const root = {};
  const document = { documentElement: root, addEventListener: (type, run) => (listeners[type] = run) };
  const post = (kind, data) => posted.push(`${kind} ${data.text}`);
  vm.runInNewContext(`(() => {${WORLD.slice(from, to)}})()`, { document, post, innerHeight: 600, addEventListener: (type, run) => (listeners[type] = run) });
  const over = (href, more = {}) =>
    listeners.mouseover({ isTrusted: true, clientY: 5, target: { closest: () => (href === null ? null : { href }) }, ...more });
  const leave = (target = root, isTrusted = true) => listeners.mouseleave({ isTrusted, target });
  const hide = () => listeners.pagehide({ isTrusted: true });
  return { posted, over, leave, hide };
}

test("a link's address is sent once while the pointer moves inside it, and cleared next to it", () => {
  const { posted, over, leave } = page();
  over("https://a.test/");
  leave({});
  over("https://a.test/");
  over("https://b.test/");
  over(null);
  over(null);
  assert.deepEqual(posted, ["status https://a.test/", "status https://b.test/", "status "]);
});

test("leaving the page clears the address", () => {
  const { posted, over, leave } = page();
  leave();
  over("https://a.test/");
  leave();
  leave();
  assert.deepEqual(posted, ["status https://a.test/", "status "]);
});

test("a page or frame that is left clears its address, and shows it again after going back", () => {
  const { posted, over, hide } = page();
  over("https://a.test/");
  hide();
  hide();
  over("https://a.test/");
  assert.deepEqual(posted, ["status https://a.test/", "status ", "status https://a.test/"]);
});

test("a page can't fake a hovered link, and a link inside a drawing breaks nothing", () => {
  const { posted, over, leave } = page();
  over("https://fake.test/", { isTrusted: false });
  over({ baseVal: "/drawn" });
  assert.deepEqual(posted, []);
  over("https://a.test/");
  leave(undefined, false);
  assert.deepEqual(posted, ["status https://a.test/"]);
});
