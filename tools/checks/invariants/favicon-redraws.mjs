import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

test("icon arrivals never request full window redraws (#16898)", () => {
  const files = [
    "crates/app/src/icon_loader.rs",
    "crates/app/src/page_icons.rs",
    "crates/app/src/backdrop.rs",
    "crates/ui/src/primitives/favicon/data_uri.rs",
  ];
  const broadcasts = files.filter((file) =>
    /\.window_order\b|\.(?:touch|refresh|refresh_favicon_windows)\s*\(/.test(production(read(file))),
  );
  assert.deepEqual(broadcasts, [], "notify only the views waiting for this icon");
});

test("plugin widget renders collect icon reads and failed page loads keep their readers (#16898)", () => {
  const shell = production(read("crates/shell/src/view.rs"));
  const widgets = production(read("crates/ui/src/shell_widgets.rs"));
  const pages = production(read("crates/app/src/page_icons.rs"));
  assert.match(shell, /\.render_scope\b/);
  assert.match(widgets, /readers::begin\(cx\)/);
  const worker = functionBody(pages, "process_page_icon_job");
  assert.match(worker, /\.apply_prepared_page_icons\(/);
  assert.doesNotMatch(worker, /if prepared\.is_empty\(\)\s*\{\s*return;/);
  assert.match(
    functionBody(pages, "look_up_page_icons"),
    /Err\(\w+\) => \{[\s\S]*?\.defer_unanswered_page_icons\(/,
  );
});
