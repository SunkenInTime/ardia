import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, music, product } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { commandScene, visit } from "./command-bar.mjs";

export default commandScene({
  spaces: [studio, music, product],
  chrome: CHROME_PRESETS.borderless,
  settings: { commandBarHistory: true },
  poster: 2.6,
  clipAlt: "Shift and forward Delete remove the Tea House Guide history suggestion while Form Studio stays open.",
  async setup(ctx) {
    await visit(ctx, "teahouse");
  },
  async act({ key, type, sleep, call, active }) {
    await key("cmd-l", 500);
    await type("teahouse", 129);
    await sleep(1200);
    await key("shift-delete", 1230);
    const { items } = await call("history.search", { profile: studio.id, query: "teahouse" });
    assert.ok(!items.some(row => row.url === url("teahouse")));
    await key("escape", 740);
    assert.equal((await active()).id, "form");
  },
});
