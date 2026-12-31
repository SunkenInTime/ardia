import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, studio, music } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export default {
  spaces: [{ ...travel, pages: travel.pages.filter(site => site.key !== "trails"), tiles: travel.tiles.slice(0, 3) }, studio, music],
  chrome: CHROME_PRESETS.compactBar,
  settings: { shareTabsAcrossWindows: false, showTabHoverMenu: false },
  tileCheck: "skip",
  poster: 4.1,
  clipAlt: "Coastal Walks arrives from another window below Madeira and opens to the trail map.",
  async setup({ call, window, sleep }) {
    const other = await call("windows.create", { profile: travel.id, url: url("trails") });
    assert.notEqual(other.id, window);
    await call("new_tab", { window: other.id, url: url("bearings"), background: true });
    await sleep(970);
    await call("windows.setFrame", { window: other.id, frame: [118, 95, 900, 630] });
    return { source: other.id, tab: other.activeTab };
  },
  async act({ call, window, move, sleep, sidebar, source, tab }) {
    const page = () => call("tabs.get", { tab });
    assert.equal((await page()).window, source);
    await move(sidebar + 234, 420);
    await sleep(710);
    await move(110, 265, 740);
    await sleep(440);
    const moved = await call("apply", { ops: [{ op: "tab.move", tabs: [tab], window, after: "madeira" }] });
    assert.ok(moved.ok, JSON.stringify(moved.error));
    await sleep(970);
    const rows = await call("tabs.list", { window, profile: travel.id });
    assert.equal(rows[rows.findIndex(row => row.id === "madeira") + 1].id, tab);
    assert.equal((await page()).window, window);
    assert.ok(!(await call("tabs.list", { window: source })).some(row => row.id === tab));
    await call("activate_tab", { tab });
    await move(sidebar + 180, 400, 690);
    await sleep(1040);
    assert.equal((await page()).active, true);
  },
};
