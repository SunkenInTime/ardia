import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import { dirname, join } from "node:path/posix";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { read } from "../../../scripts/lib/gpui-source.mjs";

const TESTS = "crates/engine/tests";
const ASKS_FOR_THE_SPACE = /\b(?:isOnActiveSpace|onActiveSpace)\b/;
const STAND_IN = /-\s*\(BOOL\)\s*isOnActiveSpace\s*\{/;

const sourcesOf = (path, text) => [...text.matchAll(/^#(?:import|include) "(\.\.\/src\/[^"]+)"/gm)].map(([, name]) => join(dirname(path), name));

test("a native engine test whose code asks for the active Space answers it itself (#18242)", () => {
  const root = fileURLToPath(new URL("../../..", import.meta.url));
  const asking = readdirSync(join(root, TESTS)).filter((name) => name.endsWith(".mm")).map((name) => `${TESTS}/${name}`).filter((path) => sourcesOf(path, read(path)).some((source) => ASKS_FOR_THE_SPACE.test(read(source))));
  assert.ok(asking.includes(`${TESTS}/kept_panels.mm`), "kept_panels.mm moved: update this check");
  assert.deepEqual(asking.filter((path) => !STAND_IN.test(read(path))), [], "another test can put a window in full screen, which moves the whole Mac to another Space: use a window class with its own isOnActiveSpace");
  assert.doesNotMatch(read(`${TESTS}/kept_panels.mm`), /\[NSWindow alloc\]/, "a plain window asks the Mac which Space is active");
});
