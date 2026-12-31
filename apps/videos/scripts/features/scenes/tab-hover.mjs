import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, kitchen, travel } from "../workspaces.mjs";

export default {
  spaces: [studio, kitchen, travel],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { showTabHoverMenu: true, showFullUrlInTabHoverMenu: false, showBookmarks: true },
  tileCheck: "skip",
  minMotion: 0.25,
  poster: 2.35,
  clipAlt: "The Form Studio hover card shows its domain and the Pin action adds a Top Apps tile.",
  async act({ call, move, click, sleep, sidebar }) {
    const row = () => call("tabs.get", { tab: "form" });
    assert.equal((await row()).pinned, null);
    await move(sidebar + 140, 392);
    await sleep(460);
    await move(113, 247, 610);
    await sleep(1450);
    await move(sidebar + 35, 248, 480);
    await click(sidebar + 76, 305);
    await sleep(830);
    const pinned = await row();
    assert.equal(pinned.pinned, "tile");
    assert.equal(pinned.active, true);
    await move(sidebar + 184, 389, 620);
    await sleep(420);
  },
};
