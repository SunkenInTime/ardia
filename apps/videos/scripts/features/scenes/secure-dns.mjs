import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, product, editorial } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";

export default settingsScene({
  spaces: [studio, product, editorial],
  chrome: CHROME_PRESETS.borderless,
  pane: "general",
  poster: 4.1,
  clipAlt: "A search for secure DNS reveals the Chromium DNS controls under Privacy in General settings.",
  async act({ call, search, sleep }) {
    assert.equal((await call("status")).engine, "mac");
    await search("secure dns");
    await sleep(1840);
  },
});
