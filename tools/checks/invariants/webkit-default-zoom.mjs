import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

test("WebKit follows the default from the live page zoom independently of the host (#7095)", () => {
  const follow = functionBody(production(read("crates/webkit/src/page/macos/mod.rs")), "follow_default_zoom");
  assert.ok(follow);
  assert.doesNotMatch(follow, /\b(?:host_of|stored_override|stored_zoom|store_zoom)\b/, "a saved site zoom belongs to future navigations");
  assert.match(follow, /\bpageZoom\(\)/);
  assert.match(follow, /\bsetPageZoom\([^)]*\)[^]*WebKitEvent::Zoom\(/);
});
