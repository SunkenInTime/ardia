import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

test("a closed window is no longer the active one, so the shortcuts from other apps come back at once", () => {
  const platform = production(read("third_party/gpui/gpui_windows/src/platform.rs"));
  assert.match(functionBody(platform, "active_window"), /\.filter\(\|inner\| !inner\.state\.fast_teardown\.dropped\(\)\)/);
  assert.match(functionBody(production(read(`${app}/shell/mod.rs`)), "watch_closed_windows"), /\bcoordinator\.wake\(\);/);
});
