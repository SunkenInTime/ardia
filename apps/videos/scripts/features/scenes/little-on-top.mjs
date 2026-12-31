import assert from "node:assert/strict";
import { CHROME_PRESETS, kitchen, travel, research } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";

export default settingsScene({
  spaces: [kitchen, travel, research],
  chrome: CHROME_PRESETS.arcSidebar,
  pane: "tabs",
  settings: { littleArdiaStaysOnTop: false },
  poster: 4.6,
  clipAlt: "A Settings search locates Keep Little Ardia on top of other windows and the default switches on for new windows.",
  async act({ call, search, sleep }) {
    const key = "littleArdiaStaysOnTop";
    assert.equal((await call("settings.get", { keys: [key] }))[key], false);
    await search("keep little ardia");
    await sleep(340);
    await call("settings.set", { values: { [key]: true } });
    await sleep(1320);
    assert.equal((await call("settings.get", { keys: [key] }))[key], true);
  },
});
