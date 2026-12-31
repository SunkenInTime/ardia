import assert from "node:assert/strict";
import { test } from "node:test";
import { read } from "../../../scripts/lib/gpui-source.mjs";

const bridge = read("crates/engine/src/macos/bridge.mm");
const app = read("crates/app/src/idle_profiles.rs");

const letsGo = (source) => {
  const body = source.match(/@"unloadIdleProfile" : \^id\([^{]*\{([\s\S]*?)\n {6}\},/)?.[1] ?? "";
  return /const uint64_t ident = ProfileIdent\(profile\);\s*NSString \*status = \[engine unloadIdleProfile:profile\] \?: @"";\s*if \(\[@\[ @"released", @"pending" \] containsObject:status\]\) \[Profiles\(\) drop:ident\];\s*return status;/.test(body);
};

test("the Mac bridge lets go of a profile the engine unloaded, and keeps one it refused to unload (#17195)", () => {
  assert.ok(letsGo(bridge), "each unload and reopen would otherwise keep one more dead profile object");
  assert.match(app, /matches!\(status\.as_str\(\), "released" \| "pending"\)/, "the app forgets the profile on the same two answers");
});

test("a hold that outlives the unload, or ends on a refusal, is noticed (#17195)", () => {
  for (const [from, to] of [
    ['if ([@[ @"released", @"pending" ] containsObject:status]) [Profiles() drop:ident];', ""],
    ['if ([@[ @"released", @"pending" ] containsObject:status]) [Profiles() drop:ident];', "[Profiles() drop:ident];"],
    ['@[ @"released", @"pending" ]', '@[ @"released", @"pending", @"busy" ]'],
  ]) {
    assert.ok(bridge.includes(from));
    assert.ok(!letsGo(bridge.replace(from, to)), to || "removed");
  }
});
