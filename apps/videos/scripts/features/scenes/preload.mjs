import assert from "node:assert/strict";
import { CHROME_PRESETS, kitchen, product, music } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";

export default settingsScene({
  spaces: [kitchen, product, music],
  chrome: CHROME_PRESETS.compactBar,
  pane: "profiles",
  poster: 3.95,
  clipAlt: "Settings highlights Preload pages for the Kitchen profile and explains which links may load early.",
  async act({ call, search, sleep }) {
    const { focusedWindow } = await call("status");
    const current = () => call("windows.get", { window: focusedWindow });
    assert.equal((await current()).profile, kitchen.id);
    await search("preload pages");
    await sleep(1650);
    assert.equal((await current()).profile, kitchen.id);
  },
});
