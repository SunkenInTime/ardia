import assert from "node:assert/strict";
import { test } from "node:test";
import { files, functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

const mac = "third_party/gpui/gpui_macos/src";

test("the 英数 and かな keys go to AppKit before a view of ours can read them as Space (#6253)", () => {
  const [beforeLock] = functionBody(production(read(`${mac}/window.rs`)), "dispatch_key_event").split(/\.lock\(\)/);
  assert.match(beforeLock, /input_mode_key::answer\(native_event, key_equivalent, interrupt\)/);
  const [beforeViews] = functionBody(production(read(`${mac}/window/native_views.rs`)), "route_send_event").split("key_down_for_native_view(");
  assert.match(beforeViews, /input_mode_key::taken_from_native_text\(this, event, interrupt\)/);
});

test("every view of ours that takes keys is one the language keys are handled for", () => {
  const takesKeys = [mac, "crates"].flatMap((dir) => files(dir, (path) => path.endsWith(".rs") && !/tests?\.rs$/.test(path)))
    .filter((path) => /(?:sel!|method)\(keyDown:\)/.test(production(read(path))));
  assert.deepEqual(takesKeys.toSorted(), [
    "crates/webkit/src/page/macos/webview.rs",
    "crates/webkit/src/page_safety.rs",
    `${mac}/window.rs`,
    `${mac}/window/native_views.rs`,
  ], "hand these keys to AppKit in the new view too (fast/input_mode_key.rs), then list its file here");
});
