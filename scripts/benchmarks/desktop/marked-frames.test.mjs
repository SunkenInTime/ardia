import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const marker = join(here, "acmark.m");
const renderer = join(here, "../../../third_party/gpui/gpui_apple/src/metal_renderer.rs");

test("the marker hooks every call GPUI's renderer shows a frame with", () => {
  const source = readFileSync(renderer, "utf8").split(/^mod tests \{/m)[0];
  const calls = new Set([...source.matchAll(/\.(present(?:[A-Z][A-Za-z]*)?|setContents)\(/g)].map(([, name]) => name));
  const hooked = new Set([...readFileSync(marker, "utf8").matchAll(/class_getInstanceMethod\([^,]+, @selector\((\w+):?\)\)/g)].map(([, name]) => name));
  for (const name of ["present", "presentDrawable", "setContents"]) assert.ok(calls.has(name), `${name} is no longer how the renderer shows a frame: update this test`);
  assert.deepEqual([...calls].filter((name) => !hooked.has(name)), [], "a frame shown this way never gets a content mark, so the speed gate would read as invalid");
});
