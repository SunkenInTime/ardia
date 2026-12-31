import assert from "node:assert/strict";
import { CHROME_PRESETS, research, engineering, kitchen } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";

export default settingsScene({
  spaces: [research, engineering, kitchen],
  chrome: CHROME_PRESETS.arcSidebar,
  pane: "general",
  poster: 4.1,
  clipAlt: "Searching for Block cookie banners brings the ad, tracker and banner switches into view together.",
  async act({ call, search, sleep }) {
    assert.equal((await call("sites.adBlocker")).enabled, true);
    await search("block cookie banners");
    await sleep(1250);
    assert.equal((await call("sites.adBlocker")).enabled, true);
  },
});
