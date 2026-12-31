import assert from "node:assert/strict";
import { CHROME_PRESETS, research, engineering, editorial } from "../workspaces.mjs";
import { mossOchre } from "../themes.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";
import { startScratchSync, syncSettings } from "./encrypted-sync.mjs";

export default settingsScene({
  spaces: [{ ...research, theme: mossOchre }, engineering, editorial],
  chrome: CHROME_PRESETS.softGlow,
  settings: syncSettings,
  pane: "tabs",
  poster: 4.8,
  clipAlt: "The What syncs checklist keeps Bookmarks selected while History and Extensions are turned off.",
  setup: startScratchSync,
  async act({ call, search, sleep, move, height, folder }) {
    const before = await call("sync.status");
    assert.equal(before.folder, folder);
    assert.ok(before.types.history && before.types.extensions && before.types.bookmarks);
    await search("What syncs");
    await move(420, Math.round(height / 2), 520);
    for (const type of ["history", "extensions"]) {
      const state = await call("sync.setType", { type, on: false });
      assert.equal(state.types[type], false);
      await sleep(980);
    }
    const after = await call("sync.status");
    assert.deepEqual(after.types, { ...before.types, history: false, extensions: false });
  },
});
