import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, travel, product } from "../workspaces.mjs";
import { indigoVelvet } from "../themes.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";
import { updateSetting } from "./memory-saver.mjs";

export default settingsScene({
  spaces: [{ ...studio, theme: indigoVelvet }, travel, product],
  chrome: CHROME_PRESETS.softGlow,
  pane: "advanced",
  settings: { busyTabWarnings: false },
  poster: 4.4,
  clipAlt: "The busy background tab warning turns on in the Performance section of Advanced settings.",
  async act({ call, search, sleep }) {
    await search("busy background");
    assert.equal((await call("settings.get", { keys: ["busyTabWarnings"] })).busyTabWarnings, false);
    await updateSetting(call, { busyTabWarnings: true });
    await sleep(1550);
  },
});
