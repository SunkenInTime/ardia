import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, studio, music } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";
import { showDetail } from "./filter-lists.mjs";

export default settingsScene({
  spaces: [engineering, studio, music],
  chrome: CHROME_PRESETS.softGlow,
  pane: "profiles",
  poster: 4.5,
  clipAlt: "A search for saved passwords opens the profile’s password list with the CSV import and export controls.",
  async act({ call, sleep, search, move, width }) {
    await search("saved passwords");
    await showDetail(call, "passwords");
    await sleep(550);
    await move(width - 195, 182, 650);
    await sleep(1050);
    assert.deepEqual(await call("passwords.prompts"), []);
  },
});
