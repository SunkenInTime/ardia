import assert from "node:assert/strict";
import { CHROME_PRESETS, kitchen, travel, engineering } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";

export default settingsScene({
  spaces: [kitchen, travel, engineering],
  chrome: CHROME_PRESETS.compactBar,
  settings: { autoGroupMeetingTabs: false },
  pane: "general",
  poster: 4.55,
  clipAlt: "Group tabs for meetings turns on in Automations while Calendar remains disconnected.",
  async act({ call, search, width, move, sleep }) {
    const enabled = async () => (await call("settings.get", { keys: ["autoGroupMeetingTabs"] })).autoGroupMeetingTabs;
    assert.equal(await enabled(), false);
    await search("group tabs for meetings");
    await move(width - 54, 180, 425);
    const result = await call("settings.set", { values: { autoGroupMeetingTabs: true } });
    assert.deepEqual(result.changed, ["autoGroupMeetingTabs"]);
    await sleep(370);
    assert.equal(await enabled(), true);
    await move(width - 248, 206, 480);
    await sleep(730);
  },
});
