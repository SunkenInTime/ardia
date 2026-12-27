import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { test } from "node:test";
import { functionBody, matches, production, read, root, withoutComments } from "../lib/gpui-source.mjs";

const HOME = "crates/ardia-app/tests/common/window_server.rs";
const asks = (code) => (code.match(/\bCGWindowList\w+/g) ?? []).length;
const testAsks = (path, text) => /\/tests?(?:\/|\.rs$)|_tests?\.\w+$/.test(path) ? asks(withoutComments(text)) : asks(withoutComments(text)) - asks(production(text));

test("macOS tests ask the window server only through helpers that can't judge too early (#17588)", () => {
  const sources = execFileSync("git", ["-C", root, "grep", "-lE", "--untracked", "CGWindowList", "--", "crates/*.rs", "crates/*.m", "crates/*.mm", "third_party/gpui/*.rs"], { encoding: "utf8" }).split("\n").filter(Boolean);
  assert.deepEqual(sources.filter((path) => testAsks(path, read(path)) > 0), [HOME],
    `AppKit shows a window before the window server lists it, by 2 s on a busy Mac: use layer_once_listed from ${HOME}`);
  const home = withoutComments(read(HOME));
  assert.deepEqual(matches(home, /^\s*pub(?:\([^)]*\))? (?:unsafe )?(\w+ \w+)/gm), ["fn layer_once_listed", "fn not_listed_yet"],
    "every other way to ask could judge an answer that came too early");
  const waits = functionBody(home, "layer_once_listed");
  assert.match(waits, /\bpump_until\(LISTED_WITHIN, \|\| \{\s*answer = layer_now\(window\);\s*answer\.is_ok\(\)\s*\}\)/, "ask again until the window is listed");
  assert.ok(Number(/\bconst LISTED_WITHIN: u64 = (\d+);/.exec(home)?.[1]) >= 10, "a busy Mac needs seconds to list a window");
});

test("the window server check finds a query in a test file and in a test module", () => {
  const query = "unsafe { CGWindowListCopyWindowInfo(8, id) };";
  assert.equal(testAsks("crates/a/tests/b.rs", `fn check() { ${query} }`), 1);
  assert.equal(testAsks("crates/a/src/b/tests.rs", `fn check() { ${query} }`), 1);
  assert.equal(testAsks("crates/a/src/b.rs", `fn hit() { ${query} }\n`), 0, "the app may ask about windows that are already there");
  assert.equal(testAsks("crates/a/src/b.rs", `fn hit() { ${query} }\n#[cfg(test)]\nmod tests {\n    fn check() { ${query} }\n}\n`), 1);
  assert.equal(testAsks("crates/a/tests/b.rs", "// CGWindowListCopyWindowInfo\n"), 0);
});
