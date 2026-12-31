import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, product, studio } from "../workspaces.mjs";
import { commandScene, warmTabs } from "./command-bar.mjs";

export default commandScene({
  spaces: [engineering, product, studio],
  chrome: CHROME_PRESETS.topToolbar,
  poster: 2.8,
  clipAlt: "Search Tabs narrows the Engineering list to System Architecture and opens its diagram.",
  async setup(ctx) {
    await warmTabs(ctx, "systems", "core");
  },
  async act({ key, type, sleep, active }) {
    await key("cmd-shift-a", 730);
    await type("architecture", 108);
    await sleep(950);
    await key("enter", 1260);
    assert.equal((await active()).id, "systems");
  },
});
