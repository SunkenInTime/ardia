import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, product, studio } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";
import { startScratchSync, syncSettings } from "./encrypted-sync.mjs";

export default settingsScene({
  spaces: [travel, product, studio],
  chrome: CHROME_PRESETS.arcSidebar,
  settings: syncSettings,
  pane: "general",
  poster: 5,
  clipAlt: "In the Travel profile, Sync All Open Tabs turns on so unpinned pages can follow the profile across computers.",
  setup: startScratchSync,
  async act({ call, search, sleep, move, width, height, folder, profile }) {
    const state = await call("sync.status");
    assert.equal(state.folder, folder);
    assert.ok(state.types.tabs && state.profiles[profile]?.enabled);
    const travelProfile = async () => (await call("profiles.list")).find(item => item.id === profile);
    assert.equal((await travelProfile()).syncTabs, false);
    await search("Sync this profile");
    await move(width - 115, Math.round(height * 0.72), 620);
    await call("sync.setOpenTabs", { profile, on: true });
    await sleep(1470);
    assert.equal((await travelProfile()).syncTabs, true);
  },
});
