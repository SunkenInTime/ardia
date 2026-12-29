import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

test("a web app's link brings Ardia forward only from Ardia or one of its web apps, never over another program", () => {
  const links = production(read(`${app}/events_pump/app_links.rs`));
  assert.match(functionBody(links, "on_show_requested"), /if app_link \{\s*self\.feed\.program_in_front\.is_ours\(\)\s*\}/);
  const front = functionBody(production(read(`${app}/main_thread/macos.rs`)), "ardia_or_its_web_app_in_front");
  assert.match(front, /frontmostApplication/);
  assert.doesNotMatch(front, /\bisActive\b|\bapp_active\(/);
});
