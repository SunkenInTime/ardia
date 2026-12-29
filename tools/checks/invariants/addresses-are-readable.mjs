import assert from "node:assert/strict";
import { test } from "node:test";
import { production, read, rust, ui } from "../../../scripts/lib/gpui-source.mjs";

test("no label shows a raw address: readable_url or display_url goes first (#18425)", () => {
  const raw = [];
  for (const path of rust(ui)) {
    for (const [label] of production(read(path)).matchAll(/SharedString::from\(\s*(?:\w+\.)*url(?:\.clone\(\)|\.to_owned\(\))?\s*\)/g)) raw.push(`${path}: ${label}`);
  }
  assert.deepEqual(raw, ["crates/ui/src/shell_widgets/tab_faces.rs: SharedString::from(url.to_owned())"]);
  assert.match(read("crates/ui/src/omnibox/mod.rs"), /let shown = readable_url\(text\);[\s\S]*?input\.set_text\(shown, select_all, cx\);/, "the address field opens with a readable address");
});
