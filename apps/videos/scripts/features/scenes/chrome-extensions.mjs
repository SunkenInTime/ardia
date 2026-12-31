import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, research, kitchen } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";

export default settingsScene({
  spaces: [editorial, research, kitchen],
  chrome: CHROME_PRESETS.rightSidebar,
  pane: "profiles",
  poster: 3.9,
  clipAlt: "A search for Get extensions brings the profile’s extension list and Open Web Store button into view.",
  async act({ call, search, move, width, height, sleep }) {
    const extensions = () => call("extensions.list", { profile: editorial.id });
    const before = await extensions();
    await search("get extensions");
    await move(width - 128, Math.round(height / 2), 710);
    await sleep(1240);
    assert.deepEqual((await extensions()).map(row => row.id), before.map(row => row.id));
  },
});
