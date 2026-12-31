import assert from "node:assert/strict";
import { CHROME_PRESETS, product, travel, editorial } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";

export default settingsScene({
  spaces: [product, travel, editorial],
  chrome: CHROME_PRESETS.compactBar,
  pane: "advanced",
  extraFiles: { "config/config.json": { settings: { launchActions: ["duplicateTab"] } } },
  poster: 4.2,
  clipAlt: "A launch action to duplicate the restored tab waits for approval under Automation rules.",
  async act({ call, search, move, width, height, sleep }) {
    const actions = await call("settings.get", { keys: ["launchActions"] });
    assert.deepEqual(actions.launchActions, ["duplicateTab"]);
    await search("automation rules");
    await move(width - 118, height - 97, 590);
    await sleep(1260);
    const tabs = await call("tabs.list", { profile: product.id });
    assert.equal(tabs.filter(tab => tab.url === "http://roadmap.example/").length, 1);
  },
});
