import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, editorial, product } from "../workspaces.mjs";
import { mossOchre } from "../themes.mjs";
import { commandScene, warmTabs } from "./command-bar.mjs";

export default commandScene({
  spaces: [{ ...travel, theme: mossOchre }, editorial, product],
  chrome: CHROME_PRESETS.softGlow,
  settings: { newTabOpens: "commandBar", newTabCommandBar: "expanded" },
  poster: 1.35,
  clipAlt: "Enter on the empty new-tab bar switches from Madeira to Coastal Walks, then back again.",
  async setup(ctx) {
    await warmTabs(ctx, "trails", "madeira");
  },
  async act({ key, state, before }) {
    for (const tab of ["trails", "madeira"]) {
      await key("cmd-t", 1320);
      await key("enter", 1050);
      const after = await state();
      assert.equal(after.activeTab, tab);
      assert.equal(after.tabs, before.tabs);
    }
  },
});
