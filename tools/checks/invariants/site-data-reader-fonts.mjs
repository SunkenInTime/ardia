import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, maskLiterals, production, read, webkit } from "../../../scripts/lib/gpui-source.mjs";

test("the hidden site-data reader turns user-installed fonts off before it makes its web view (#15376)", () => {
  const reader = functionBody(maskLiterals(production(read(`${webkit}/site_data/native.rs`))), "reader_for");
  const [setup, view] = reader.split("WKWebView::initWithFrame_configuration");
  const guard = setup.match(/\bif preferences\.respondsToSelector\(sel!\(_setShouldAllowUserInstalledFonts:\)\)\s*\{([^{}]*)\}\s*$/);
  assert.ok(guard, "check that WebKit supports the private setter before creating the view");
  assert.match(setup.slice(0, guard.index), /\blet preferences = configuration\.preferences\(\);\s*$/);
  assert.match(guard[1], /msg_send!\[&\*preferences,\s*_setShouldAllowUserInstalledFonts:\s*false\]/,
    "with fonts on, WebKit asks macOS for every font on the main thread when the blank reader page loads");
  assert.match(view, /^\s*\([^;{}]*,\s*&configuration\s*,?\s*\)\s*\}/,
    "the reader must use the configuration whose preferences were changed");
});
