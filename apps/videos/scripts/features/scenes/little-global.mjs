import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, engineering, kitchen } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";

export default settingsScene({
  spaces: [travel, engineering, kitchen],
  chrome: CHROME_PRESETS.rightSidebar,
  pane: "tabs",
  settings: { littleArdiaShortcutFromAnyApp: false },
  poster: 4.4,
  clipAlt: "Searching Settings for global shortcut reveals Shortcut opens Little Ardia from other apps, then the switch turns on.",
  async act({ call, search, sleep }) {
    const key = "littleArdiaShortcutFromAnyApp";
    assert.equal((await call("settings.get", { keys: [key] }))[key], false);
    await search("global shortcut");
    await sleep(360);
    await call("settings.set", { values: { [key]: true } });
    await sleep(1380);
    assert.equal((await call("settings.get", { keys: [key] }))[key], true);
  },
});
