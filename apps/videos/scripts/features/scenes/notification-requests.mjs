import assert from "node:assert/strict";
import { CHROME_PRESETS, kitchen, travel, studio } from "../workspaces.mjs";
import { mossOchre } from "../themes.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";
import { updateSetting } from "./memory-saver.mjs";
import { showDetail } from "./filter-lists.mjs";

export default settingsScene({
  spaces: [{ ...kitchen, theme: mossOchre }, travel, studio],
  chrome: CHROME_PRESETS.arcSidebar,
  pane: "profiles",
  settings: { blockNotificationRequests: false },
  poster: 3.65,
  clipAlt: "The notification request switch turns on below the autoplay control in Site settings.",
  async act({ call, move, sleep, width }) {
    await move(432, 326, 670);
    await sleep(290);
    await showDetail(call, "sites");
    await sleep(730);
    assert.equal((await call("settings.get", { keys: ["blockNotificationRequests"] })).blockNotificationRequests, false);
    await move(width - 72, 194, 760);
    await sleep(240);
    await updateSetting(call, { blockNotificationRequests: true });
    await sleep(1510);
  },
});
