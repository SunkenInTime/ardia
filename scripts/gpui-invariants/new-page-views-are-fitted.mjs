import assert from "node:assert/strict";
import { test } from "node:test";
import { maskLiterals, read, withoutComments } from "../lib/gpui-source.mjs";

test("a new page view is fitted when its document commits, not at the next resize (#18857)", () => {
  const bridge = maskLiterals(withoutComments(read("crates/ardia-engine/src/macos/bridge.mm")));
  const staging = maskLiterals(withoutComments(read("third_party/gpui/gpui_macos/src/window/native_views/staging.rs")));
  assert.match(bridge, /- \(void\)tabDidCommitDocument:\(ArdiaCoreTab \*\)tab \{\s*FitNewPageView\(tab\);/,
    "every reload can make a new page view, and Core Animation rounds its layer up to whole points");
  assert.match(bridge, /static void FitNewPageView\([^)]*\) \{[^}]*\bgpui_v1_fitPage:page\]/);
  assert.match(staging, /sel!\(gpui_v1_fitPage:\),\s*fit_page\b/, "the bridge finds the method by its name and skips it without a word when it is gone");
  assert.match(staging, /fn fit_page\([^{]*\{[^}]*\bfit_render_widget_layers\(page\)/);
});
