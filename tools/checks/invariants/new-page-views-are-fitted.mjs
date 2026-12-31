import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, maskLiterals, readCode } from "../../../scripts/lib/gpui-source.mjs";

test("background pages get the widget layer fit when parked, before the toolbar resizes the shelf (#19291)", () => {
  const park = functionBody(maskLiterals(readCode("crates/app/src/hidden_pages/macos.rs")), "park");
  assert.match(park, /shelf,\s*addSubview:\s*&\*(\w+)\];\s*\}\s*gpui_macos::fit_page_layers\(&\1\)/,
    "a parked page can follow the toolbar before it commits a document or joins a visible container");
});

test("a new page view is fitted when its document commits, not at the next resize (#18857)", () => {
  const bridge = maskLiterals(readCode("crates/engine/src/macos/bridge.mm"));
  const staging = maskLiterals(readCode("third_party/gpui/gpui_macos/src/window/native_views/staging.rs"));
  assert.match(bridge, /- \(void\)tabDidCommitDocument:\(ArdiaCoreTab \*\)tab \{\s*FitNewPageView\(tab\);/,
    "every reload can make a new page view, and Core Animation rounds its layer up to whole points");
  assert.match(bridge, /static void FitNewPageView\([^)]*\) \{[^}]*\bgpui_v1_fitPage:page\]/);
  assert.match(staging, /sel!\(gpui_v1_fitPage:\),\s*fit_page\b/, "the bridge finds the method by its name and skips it without a word when it is gone");
  assert.match(staging, /fn fit_page\([^{]*\{[^}]*\bfit_render_widget_layers\(page\)/);
});
