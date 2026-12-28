import assert from "node:assert/strict";
import { test } from "node:test";
import { files, production, read } from "../lib/gpui-source.mjs";

const tracked = { gpui_linux: "#18699" };

test("a system that takes drags takes files, links and text (#18683)", () => {
  const sources = files("third_party/gpui", (path) => path.endsWith(".rs") && !path.endsWith("/tests.rs")).map((path) => [path.split("/")[2], production(read(path))]);
  const sending = (event) => [...new Set(sources.filter(([crate, code]) => crate !== "gpui" && new RegExp(`FileDropEvent::${event}\\s*\\{`).test(code)).map(([crate]) => crate))].sort();
  const takesDrags = sending("Pending");
  assert.deepEqual(sending("Entered"), takesDrags);
  assert.deepEqual(sending("ItemsEntered"), takesDrags.filter((crate) => !(crate in tracked)), "read links and text from the drag and send FileDropEvent::ItemsEntered; a system that does so leaves the tracked list");
});
