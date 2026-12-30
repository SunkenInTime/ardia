import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

for (const backend of ["wayland", "x11"]) {
  test(`${backend} exposes closed choices on AT-SPI activation and updates (#18799)`, () => {
    const source = production(read(`third_party/gpui/gpui_linux/src/linux/${backend}/window.rs`));
    assert.match(functionBody(source, "request_initial_tree"), /\.map\(crate::fast::a11y::for_at_spi\)/);
    assert.match(functionBody(source, "a11y_tree_update"), /update_if_active\(\|\| crate::fast::a11y::for_at_spi\(tree_update\)\)/);
  });
}
