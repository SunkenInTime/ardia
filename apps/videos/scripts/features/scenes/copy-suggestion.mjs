import assert from "node:assert/strict";
import { CHROME_PRESETS, music, travel, editorial } from "../workspaces.mjs";
import { commandScene } from "./command-bar.mjs";

export default commandScene({
  spaces: [music, travel, editorial],
  chrome: CHROME_PRESETS.compactBar,
  poster: 3.05,
  clipAlt: "Copy URL copies the Vinyl Index result, then pasting reveals its address above Liner Notes.",
  async act({ key, type, sleep, state, before }) {
    await key("cmd-l", 450);
    await type("vinyl", 145);
    await sleep(860);
    await key("cmd-shift-c", 970);
    await key("cmd-a", 180);
    await key("cmd-v", 1100);
    await key("escape", 650);
    const after = await state();
    assert.equal(after.activeTab, "liner");
    assert.equal(after.tabs, before.tabs);
  },
});
