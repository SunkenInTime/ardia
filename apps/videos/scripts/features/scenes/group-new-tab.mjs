import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, music, product } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export default {
  spaces: [{ ...travel, pages: travel.pages.filter(site => site.key !== "tides") }, music, product],
  chrome: CHROME_PRESETS.softGlow,
  settings: { newTabOpens: "page", showTabHoverMenu: false },
  tileCheck: "skip",
  poster: 3.5,
  clipAlt: "A new Tide Table tab joins Madeira and Coastal Walks in the Weekend group.",
  async setup({ call }) {
    const made = await call("apply", { ops: [{
      op: "group.create", tabs: ["madeira", "trails"], name: "Weekend", color: "orange", pinned: false, collapsed: false,
    }] });
    assert.ok(made.ok, JSON.stringify(made.error));
    await call("activate_tab", { tab: "madeira" });
    return { group: made.results[0].group };
  },
  async act({ call, input, window, group, move, sleep, sidebar }) {
    await move(sidebar + 133, 409);
    await move(107, 317, 620);
    await sleep(470);
    await input({ type: "key", key: "cmd-alt-t" });
    await sleep(560);
    const tab = (await call("windows.get", { window })).activeTab;
    assert.ok(tab && !travel.pages.some(page => page.key === tab));
    assert.equal((await call("tabs.get", { tab })).group, group);
    await call("tabs.navigate", { tab, url: url("tides") });
    await move(sidebar + 192, 349, 660);
    await sleep(1100);
    const opened = await call("tabs.get", { tab });
    assert.equal(opened.url, url("tides"));
    assert.equal(opened.group, group);
    assert.equal(opened.active, true);
    await sleep(950);
  },
};
