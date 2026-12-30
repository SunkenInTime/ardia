import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, maskLiterals, production, read } from "../../../scripts/lib/gpui-source.mjs";

const source = maskLiterals(production(read("crates/webkit/src/content_rules/mac.rs")));

for (const name of ["load", "look_up"]) {
  test(`WebKit ${name} falls back to compilation without releasing waiting pages (#18431)`, () => {
    const body = functionBody(source, name);
    assert.match(body, /\bcompile\s*\(/);
    assert.doesNotMatch(body, /\b(?:mark_ready|flush_waiters)\s*\(|\.ready\s*=/);
  });
}

test("WebKit attaches content rules before releasing waiting pages (#18431)", () => {
  assert.match(functionBody(source, "install"), /\bapply_all\(\);\s*mark_ready\(\);/);
  assert.doesNotMatch(functionBody(source, "finish_loading"), /\bmark_ready\s*\(/);
});
