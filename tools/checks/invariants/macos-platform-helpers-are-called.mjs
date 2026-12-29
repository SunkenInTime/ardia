import assert from "node:assert/strict";
import { test } from "node:test";
import { maskLiterals, matches, production, read, rust, rustFns } from "../../../scripts/lib/gpui-source.mjs";

const fnBlock = (body) => {
  const open = body.indexOf("{");
  if (open < 0) return body;
  for (let at = open, depth = 0; at < body.length; at++) {
    if (body[at] === "{") depth++;
    else if (body[at] === "}" && --depth === 0) return body.slice(0, at + 1);
  }
  return body;
};

const nonTestCode = (text) => {
  let code = maskLiterals(production(text));
  for (const fn of rustFns(code)) {
    if (fn.test) code = code.replace(fnBlock(fn.body), "");
  }
  return code;
};

const uncalledFunctions = (source, callers) => {
  const code = [source, ...callers].map(nonTestCode);
  return matches(code[0], /^pub fn (\w+)/gm).filter((name) => !code.some((text) => new RegExp(`(?<!\\bfn )\\b${name}\\b`).test(text)));
};

test("the app calls every macOS platform helper the engine crate offers, so a port can't leave one behind like Handoff", () => {
  const source = "pub fn offered() {}\npub fn forgotten() {}\npub fn test_only() {}\npub fn string_only() {}\n#[cfg(test)]\nmod tests {\n    fn covers() { forgotten(); }\n}\n";
  const caller = [
    "#[test]",
    "fn covers_test_only() {",
    "    platform::test_only();",
    "}",
    "#[gpui::test]",
    "async fn covers_gpui_test() {",
    "    platform::test_only();",
    "}",
    "const CALLER: fn() = offered;",
    'fn main() { let _ = "string_only()"; }',
  ].join("\n");
  assert.deepEqual(uncalledFunctions(source, [caller]), ["forgotten", "test_only", "string_only"]);
  const platform = "crates/engine/src/macos/platform.rs";
  const uncalledOnPurpose = {
    answer_terminate: "the app answers a quit through the engine's answerTerminate op",
    background_guard_installed: "AppKit tests read it",
    close_foreign_window: "native window tests reach the bridge's own Close Tab path through it",
    install_bridge_host_for_test: "AppKit tests install a test bridge host through it",
    open_external_url: "the app opens links through native_ui/shell/links.rs",
    set_terminate_check_interval: "AppKit tests shorten the quit check",
    window_levels: "AppKit tests read it",
  };
  const callers = rust("crates").filter((path) => path !== platform).map(read);
  assert.deepEqual(uncalledFunctions(read(platform), callers).sort(), Object.keys(uncalledOnPurpose).sort());
});
