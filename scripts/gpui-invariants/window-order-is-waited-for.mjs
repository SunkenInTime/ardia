import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { test } from "node:test";
import { functionBody, matches, read, root, withoutComments } from "../lib/gpui-source.mjs";

const HOME = "crates/ardia-app/tests/common/window_server.rs";
const APP_READS = {
  "crates/ardia-app/src/hosted_input.rs": 1,
  "crates/ardia-app/src/link_activation/mac/order.rs": 3,
  "crates/ardia-app/src/meadow/macos.rs": 1,
  "crates/ardia-app/src/pip_activation/macos.rs": 2,
  "crates/ardia-app/src/scripting/mac.rs": 3,
  "crates/ardia-engine/src/macos/pip/ArdiaPiPController+Swipe.mm": 1,
  "crates/ardia-engine/src/macos/sheets/kept_panels.mm": 1,
  "third_party/gpui/gpui_macos/src/window.rs": 2,
};
const reads = (code, path) => (withoutComments(code, path).match(/\bordered(?:Windows|Index)\b/g) ?? []).length;
const readsBy = (sources) => Object.fromEntries(sources.map(([path, text]) => [path, reads(text, path)]).filter(([path, count]) => count > 0 && path !== HOME));

function judgesTooEarly(home) {
  const body = functionBody(home, "once_stacked") ?? "";
  const problems = [];
  if (!/\bpump_until\(LISTED_WITHIN, \|\| \{\s*places = places_now\(windows\);\s*front_to_back\(&places\)\s*\}\)/.test(body)) problems.push("it doesn't look again until the windows stand as expected");
  if (matches(body, /\bplaces\s*=\s*([^=][^;]*);/g).some((value) => value !== "places_now(windows)") || (body.match(/\bplaces\s*=(?!=)/g) ?? []).length !== 2) problems.push("its places aren't only what it saw last");
  if (/\breturn\b/.test(body) || !/\bif front_to_back\(&places\) \{\s*Ok\(\(\)\)\s*\} else \{\s*Err\(/.test(body) || (body.match(/\bOk\(/g) ?? []).length !== 1) problems.push("it passes without the windows standing as expected");
  return problems;
}

test("macOS tests wait for the order of windows, since AppKit's answer can lag behind the window server (#18422)", () => {
  const readers = execFileSync("git", ["-C", root, "grep", "-lE", "--untracked", "ordered(Windows|Index)", "--", "crates/*.rs", "crates/*.m", "crates/*.mm", "third_party/gpui/*.rs"], { encoding: "utf8" }).trim().split("\n");
  assert.ok(readers.includes(HOME));
  assert.deepEqual(readsBy(readers.map((path) => [path, read(path)])), APP_READS,
    `a test uses once_stacked from ${HOME}. Change a number here only for a read by the app itself`);
  assert.deepEqual(judgesTooEarly(withoutComments(read(HOME))), []);
});

test("the window order check counts every read, wherever a test stands", () => {
  const once = "let index: isize = unsafe { msg_send![window, orderedIndex] };";
  const app = `fn front() { ${once} }\n`;
  const counted = (path, text) => readsBy([[path, text]])[path] ?? 0;
  assert.equal(counted("crates/a/src/b.rs", app), 1);
  for (const [where, added] of [
    ["a test module", `#[cfg(test)]\nmod tests {\n    fn check() { ${once} }\n}\n`],
    ["a test module with another attribute", `#[cfg(test)]\n#[allow(unused)]\nmod tests {\n    fn check() { ${once} }\n}\n`],
    ["a test outside a module", `#[test]\nfn check() { ${once} }\n`],
  ]) assert.equal(counted("crates/a/src/b.rs", app + added), 2, where);
  assert.equal(counted("crates/a/tests/b.rs", "msg_send![app, orderedWindows]"), 1);
  assert.equal(counted("crates/a/tests/b.rs", `// ${once}\n`), 0);
  assert.equal(counted(HOME, app), 0);
});

test("the window order check finds a helper that doesn't wait", () => {
  const home = withoutComments(read(HOME));
  for (const [what, from, to] of [
    ["it looks once", "            places = places_now(windows);\n", ""],
    ["it returns before the wait", "    if !front_to_back(&places) {", "    if places.is_empty() { return Ok(()); }\n    if !front_to_back(&places) {"],
    ["it forgets what it saw", "    if front_to_back(&places) {", "    places = Vec::new();\n    if front_to_back(&places) {"],
    ["it always passes", "    if front_to_back(&places) {", "    if true {"],
  ]) {
    assert.equal(home.split(from).length, 2, what);
    assert.notDeepEqual(judgesTooEarly(home.replace(from, to)), [], what);
  }
});
