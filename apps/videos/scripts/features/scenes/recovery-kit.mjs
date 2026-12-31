import assert from "node:assert/strict";
import { CHROME_PRESETS, kitchen, music, research } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";
import { scratchSync, syncSettings, turnOnPoint, waitForSync } from "./encrypted-sync.mjs";

export default settingsScene({
  spaces: [kitchen, music, research],
  chrome: CHROME_PRESETS.rightSidebar,
  settings: syncSettings,
  pane: "general",
  poster: 4.45,
  clipAlt: "Turning on Sync opens Save Your Recovery Kit with a masked preview and a reminder to store it separately.",
  setup: scratchSync,
  async act({ call, search, move, click, sleep, width, height, folder }) {
    await search("Sync");
    await click(...turnOnPoint(width, height));
    const state = await waitForSync({ call, sleep, folder });
    assert.equal(state.enabled, true);
    await move(Math.round(width / 2) - 65, Math.round(height / 2) + 82, 680);
    await sleep(1540);
    assert.equal((await call("sync.status")).folder, folder);
  },
});
