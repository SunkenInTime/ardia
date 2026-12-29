import assert from "node:assert/strict";
import { globSync } from "node:fs";
import { test } from "node:test";
import { engine, matches, production, read, root, rustFns } from "../../../scripts/lib/gpui-source.mjs";

test("the Mac engine reports every page event that Linux and Windows report (#17826)", () => {
  const page = rustFns(production(read(`${engine}/desktop.rs`))).find((fn) => !fn.test && fn.body.includes('"questionShown" =>'));
  const elsewhere = new Set(matches(page.body, /EngineEvent::(\w+)/g));
  assert.ok(elsewhere.size > 15, "the Linux and Windows page events are found");
  elsewhere.delete("Service");
  const arms = production(read(`${engine}/bridge_event.rs`)).split(/^ {8}(?=")/m).slice(1);
  const sources = globSync("macos/**/*.{mm,h}", { cwd: `${root}${engine}` }).map((file) => read(`${engine}/${file}`)).join("\n");
  const sent = arms.filter((arm) => sources.includes(`@${arm.match(/^"\w+"/)[0]}`));
  const missing = [...elsewhere].filter((event) => !sent.some((arm) => new RegExp(`EngineEvent::${event}\\b`).test(arm)));
  assert.deepEqual(missing, [], "send it from the Mac bridge and decode it in decode_bridge_value");
  assert.match(read("engine/core/src/ardia/core/ac_tab_bridge.mm"), /notify:@selector\(tabDidShowQuestion:\)/, "the engine says when a page asks");
});
