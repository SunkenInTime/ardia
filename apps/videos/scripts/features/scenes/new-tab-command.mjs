import assert from "node:assert/strict";
import { CHROME_PRESETS, research, travel, kitchen } from "../workspaces.mjs";
import { commandScene } from "./command-bar.mjs";

export default commandScene({
  spaces: [research, travel, kitchen],
  chrome: CHROME_PRESETS.rightSidebar,
  tileCheck: "skip",
  settings: { newTabOpens: "commandBar" },
  poster: 3,
  clipAlt: "A new-tab search for laurel forests floats over Fern Atlas, then Escape returns to the same page.",
  async act({ key, type, sleep, state, before }) {
    await key("cmd-t", 800);
    await type("laurel forests", 104);
    await sleep(1200);
    await key("escape", 960);
    const after = await state();
    assert.equal(after.tabs, before.tabs);
    assert.equal(after.activeTab, "herbarium");
  },
});
