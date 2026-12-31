import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, editorial, music } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";

const binding = ["s", "control", "option", "command"];

export default settingsScene({
  spaces: [studio, editorial, music],
  chrome: CHROME_PRESETS.topToolbar,
  pane: "shortcuts",
  settings: { shortcuts: { searchWithLittleArdia: binding } },
  poster: 4.35,
  clipAlt: "Searching Settings for a custom Control-Option-Command-S shortcut reveals Search with Little Ardia in Keyboard shortcuts.",
  async act({ call, search, sleep }) {
    const read = async () => (await call("settings.get", { keys: ["shortcuts"] })).shortcuts;
    const before = await read();
    assert.deepEqual(before.searchWithLittleArdia, binding);
    await search("ctrl alt cmd s");
    await sleep(1730);
    assert.deepEqual(await read(), before);
  },
});
