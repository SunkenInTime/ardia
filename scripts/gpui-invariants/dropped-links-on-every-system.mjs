import assert from "node:assert/strict";
import { test } from "node:test";
import { files, production, read } from "../lib/gpui-source.mjs";

test("a system that takes drags takes files, links and text (#18683, #18699)", () => {
  const sources = files("third_party/gpui", (path) => path.endsWith(".rs") && !path.endsWith("/tests.rs")).map((path) => [path.split("/")[2], production(read(path))]);
  const sending = (event) => [...new Set(sources.filter(([crate, code]) => crate !== "gpui" && new RegExp(`FileDropEvent::${event}\\s*\\{`).test(code)).map(([crate]) => crate))].sort();
  const takesDrags = sending("Pending");
  assert.deepEqual(sending("Entered"), takesDrags);
  assert.deepEqual(sending("ItemsEntered"), takesDrags, "read links and text from the drag and send FileDropEvent::ItemsEntered");
});

const TAKES = /get_property\(\s*false,[\s\S]*if reply\.type_ == atoms\.INCR \{[^}]*return None;\s*\}[\s\S]*delete_property\(/;

const wakesASender = (code) => {
  const taking = code.match(/fn xdnd_take_data\([\s\S]*?\n\}/)?.[0] ?? "";
  return !TAKES.test(taking) || (taking.match(/delete_property\(/g) ?? []).length !== 1;
};

test("X11 never deletes the marker of a drag that comes in pieces, because that tells the program to start sending", () => {
  const code = production(read("third_party/gpui/gpui_linux/src/linux/x11/client.rs"));
  assert.equal(wakesASender(code), false);
  const at = code.indexOf("fn xdnd_take_data(");
  for (const [from, to] of [[/get_property\(\s*false,/, "get_property(true,"], [/if reply\.type_ == atoms\.INCR \{/, "xcb_connection.delete_property(event.requestor, event.property);\n    $&"]]) {
    assert.match(code.slice(at), from);
    assert.ok(wakesASender(code.slice(0, at) + code.slice(at).replace(from, to)), String(from));
  }
});
