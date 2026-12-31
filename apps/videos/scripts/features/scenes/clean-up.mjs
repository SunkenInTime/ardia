import assert from "node:assert/strict";
import { CHROME_PRESETS, research, editorial, music } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { favicon } from "../icons.mjs";

export default {
  spaces: [research, editorial, music],
  chrome: CHROME_PRESETS.rightSidebar,
  settings: { cleanUpInactiveTabsAfterMinutes: null, showTabHoverMenu: false },
  extraTabs: [
    { id: "old-notes", profileId: research.id, url: url("field") + "#april", title: "April notes", favicon: favicon("book") },
    { id: "old-plot", profileId: research.id, url: url("plots") + "#south", title: "Southern plots", favicon: favicon("route") },
  ],
  tileCheck: "skip",
  minMotion: 0.15,
  poster: 3.5,
  clipAlt: "Clean Up Tabs removes two old field notes while the recent survey pages stay open.",
  async act({ call, input, move, sleep, width, sidebar, window }) {
    const rows = () => call("tabs.list", { window, profile: research.id });
    const before = await rows();
    assert.ok(this.extraTabs.every(old => before.some(row => row.id === old.id)));
    await move(width - sidebar - 189, 390);
    await sleep(600);
    await move(width - sidebar / 2, 489, 710);
    await sleep(620);
    await input({ type: "key", key: "cmd-alt-k" });
    await sleep(1180);
    const after = await rows();
    assert.deepEqual(before.filter(row => !after.some(current => current.id === row.id)).map(row => row.id).sort(), ["old-notes", "old-plot"]);
    await move(width - sidebar - 170, 383, 680);
    await sleep(1010);
  },
};
