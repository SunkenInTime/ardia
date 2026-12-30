import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

test("the portal receives the complete registry update before binding shortcuts (#16560)", () => {
  const root = "crates/app/src/global_hotkey";
  const registry = production(read(`${root}/registry.rs`));
  const portal = production(read(`${root}/linux/portal.rs`));
  const sync = functionBody(registry, "sync") ?? "";
  assert.match(sync, /self\.claim\([\s\S]*adapter\.commit\(\)/);
  for (const operation of ["register", "unregister"]) {
    assert.doesNotMatch(functionBody(portal, operation) ?? "", /unbounded_send/);
  }
  assert.doesNotMatch(portal, /\.bind_shortcuts\(\s*&session,\s*&\[/);
});
