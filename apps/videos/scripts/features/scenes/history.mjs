import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, editorial, studio } from "../workspaces.mjs";
import { commandScene, visit } from "./command-bar.mjs";

export default commandScene({
  spaces: [travel, editorial, studio],
  chrome: CHROME_PRESETS.softGlow,
  poster: 3.25,
  clipAlt: "History opens from the Madeira guide and filters recent visits to the Tea House Guide.",
  async setup(ctx) {
    await visit(ctx, "teahouse", "herbarium", "ferries", "trails");
  },
  async act({ key, type, sleep, active, call }) {
    await key("cmd-y", 1230);
    assert.match((await active()).url, /^ardia:\/\/history\/?$/);
    await type("tea", 203);
    await sleep(1280);
    const { items } = await call("history.search", { profile: travel.id, query: "tea" });
    assert.ok(items.some(item => item.title === "Tea House Guide"));
    await key("cmd-a", 170);
    await key("backspace", 1070);
  },
});
