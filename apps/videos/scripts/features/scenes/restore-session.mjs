import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, editorial, studio } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";
import { updateSetting } from "./memory-saver.mjs";

export default settingsScene({
  spaces: [travel, editorial, studio],
  chrome: CHROME_PRESETS.borderless,
  pane: "general",
  settings: { restoreTabsUnloaded: false },
  poster: 4.3,
  clipAlt: "Searching for restore brings up When Ardia quits, which changes to Keep tabs unloaded.",
  async act({ call, search, sleep }) {
    await search("restore");
    const keys = ["restoreSession", "restoreTabsUnloaded"];
    assert.deepEqual(await call("settings.get", { keys }), { restoreSession: true, restoreTabsUnloaded: false });
    await sleep(380);
    await updateSetting(call, { restoreSession: true, restoreTabsUnloaded: true });
    await sleep(1610);
  },
});
