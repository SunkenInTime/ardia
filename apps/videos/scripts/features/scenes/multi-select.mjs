import assert from "node:assert/strict";
import { CHROME_PRESETS, music, studio, research } from "../workspaces.mjs";

export default {
  spaces: [music, studio, research],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { showTabHoverMenu: false },
  tileCheck: "skip",
  minMotion: 0.25,
  poster: 2.2,
  clipAlt: "A Shift-click selects three Music tabs and one shortcut groups all three.",
  async act({ call, input, move, sleep, sidebar, window }) {
    await move(sidebar + 124, 425);
    await move(103, 247, 600);
    await sleep(400);
    await move(98, 320, 520);
    await input({ type: "click", native: true, x: 98, y: 320, mods: "shift" });
    await sleep(1160);
    await input({ type: "key", key: "ctrl-cmd-n" });
    await sleep(600);
    const group = (await call("tabs.get", { tab: "liner" })).group;
    assert.ok(group);
    const rows = await call("tabs.list", { window, profile: music.id });
    assert.deepEqual(rows.filter(row => row.group === group).map(row => row.id).sort(), ["liner", "live", "vinyl"]);
    await move(sidebar + 121, 375, 670);
    await sleep(880);
  },
};
