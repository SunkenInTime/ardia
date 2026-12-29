import assert from "node:assert/strict";
import { test } from "node:test";
import { files, production, read, ui } from "../../../scripts/lib/gpui-source.mjs";

test("browser window text names a click's modifier key for the platform it runs on", () => {
  const sources = ["sidebar", "content", "popovers", "window", "site"].flatMap((dir) => files(`${ui}/${dir}`, (path) => path.endsWith(".rs")));
  const found = sources.filter((path) => /[⌥⌘⇧⌃]-click/.test(production(read(path))));
  assert.deepEqual(found, [], "use platform_copy::ALT_KEY_LABEL: Windows and Linux keyboards have no such key signs");
});
