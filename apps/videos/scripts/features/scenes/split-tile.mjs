import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, music, studio } from "../workspaces.mjs";

const tabs = ["core", "systems"];
const pair = { ...engineering, tiles: engineering.pages.slice(0, 2), pages: engineering.pages.slice(2) };

export default {
  spaces: [pair, music, studio],
  chrome: CHROME_PRESETS.arcSidebar,
  settings: { showTabHoverMenu: false },
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 2.6,
  clipAlt: "The Core API and System Architecture tiles join into one divided card as their pages open side by side.",
  async setup({ call, sleep }) {
    for (const tab of ["systems", "core"]) {
      await call("activate_tab", { tab });
      await sleep(800);
    }
  },
  async act({ call, move, click, sleep, sidebar, window }) {
    await move(sidebar + 230, 350);
    await sleep(520);
    await move(sidebar / 4, 104, 620);
    assert.deepEqual(await call("splits.list", { window }), []);
    await call("splits.create", { tabs, orientation: "horizontal" });
    await move(sidebar + 100, 320, 630);
    await sleep(980);
    const [split] = await call("splits.list", { window });
    assert.deepEqual(split?.tabs, tabs);
    for (const tab of tabs) {
      const tile = await call("tabs.get", { tab });
      assert.equal(tile.pinned, "tile");
      assert.equal(tile.split, split.id);
    }
    await click(sidebar * 0.75, 104);
    await move(940, 410, 810);
    await sleep(950);
    assert.equal((await call("windows.get", { window })).activeTab, "systems");
  },
};
