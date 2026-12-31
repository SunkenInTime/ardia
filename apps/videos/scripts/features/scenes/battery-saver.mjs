import assert from "node:assert/strict";
import { CHROME_PRESETS, music, editorial, product } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";
import { updateSetting } from "./memory-saver.mjs";

export default settingsScene({
  spaces: [music, editorial, product],
  chrome: CHROME_PRESETS.rightSidebar,
  pane: "advanced",
  settings: { batterySaverWhen: "lowBattery" },
  poster: 4.45,
  clipAlt: "A search reveals Battery Saver, then the choice changes from low battery to When unplugged.",
  async act({ call, search, sleep }) {
    await search("battery saver");
    assert.equal((await call("settings.get", { keys: ["batterySaverWhen"] })).batterySaverWhen, "lowBattery");
    await updateSetting(call, { batterySaverWhen: "unplugged" });
    await sleep(1650);
  },
});
