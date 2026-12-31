import assert from "node:assert/strict";
import { CHROME_PRESETS, product, studio, research } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";

export default settingsScene({
  spaces: [product, studio, research],
  chrome: CHROME_PRESETS.topToolbar,
  pane: "general",
  poster: 4.15,
  clipAlt: "A search for Version scrolls General settings to Updates and the current Ardia build.",
  async act({ call, search, sleep }) {
    const { version } = await call("status");
    assert.ok(version);
    await search("version");
    await sleep(1930);
    assert.equal((await call("status")).version, version);
  },
});
