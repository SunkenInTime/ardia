import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import vm from "node:vm";

const WORLD = readFileSync(new URL("../crates/ardia-webkit/assets/webkit/world.js", import.meta.url), "utf8");
const START = "  let typed = false;\n";
const END = 'typed && post("typed"));\n';

function page() {
  const from = WORLD.indexOf(START);
  const to = WORLD.indexOf(END, from);
  assert.ok(from > 0 && to > from, "world.js notes typing in one block");
  const listeners = {};
  const posted = [];
  const addEventListener = (type, run) => (listeners[type] ??= []).push(run);
  vm.runInNewContext(`(() => {${WORLD.slice(from, to + END.length)}})()`, { addEventListener, post: (kind) => posted.push(kind) });
  const send = (type, field, more = {}) => {
    const event = { isTrusted: true, target: field, composedPath: () => [field], ...more };
    for (const run of listeners[type] ?? []) run(event);
  };
  return { posted, send };
}

const input = (type) => ({ tagName: "INPUT", type });

test("typing in a text field, a text area or an editable element is noted once", () => {
  for (const field of [input("text"), input("email"), input("search"), input("password"), input("date"), { tagName: "TEXTAREA" }, { tagName: "DIV" }]) {
    const { posted, send } = page();
    send("input", field);
    send("input", field);
    assert.deepEqual(posted, ["typed"], JSON.stringify(field));
  }
});

test("a click on a checkbox, slider or list is not typing", () => {
  for (const field of [...["checkbox", "radio", "range", "color", "file"].map(input), { tagName: "SELECT" }]) {
    const { posted, send } = page();
    send("input", field);
    assert.deepEqual(posted, [], JSON.stringify(field));
    send("input", input("text"));
    assert.deepEqual(posted, ["typed"], "text typed later still counts");
  }
});

test("an editor that handles the text itself is noted before it cancels the input", () => {
  const { posted, send } = page();
  send("beforeinput", { tagName: "DIV" });
  assert.deepEqual(posted, ["typed"]);
});

test("a field inside a component counts as itself, and a script's own events never count", () => {
  const { posted, send } = page();
  send("input", { tagName: "MY-SWITCH" }, { composedPath: () => [input("checkbox")] });
  send("input", input("text"), { isTrusted: false });
  assert.deepEqual(posted, []);
  send("input", { tagName: "MY-FIELD" }, { composedPath: () => [] });
  assert.deepEqual(posted, ["typed"], "a closed component counts, to be safe");
});

test("a page that comes back from the page cache reports its typed text again", () => {
  const { posted, send } = page();
  send("pageshow", null, { persisted: true });
  assert.deepEqual(posted, []);
  send("input", input("text"));
  send("pageshow", null, { persisted: true });
  assert.deepEqual(posted, ["typed", "typed"]);
});
