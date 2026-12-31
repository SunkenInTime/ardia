import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, kitchen, travel } from "../workspaces.mjs";
import { url } from "../seed.mjs";

const journal = { ...editorial, tiles: [editorial.pages[0], editorial.tiles[1]], pages: editorial.pages.slice(1) };

export default {
  spaces: [journal, kitchen, travel],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { showTabHoverMenu: false },
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 3.2,
  clipAlt: "Command-clicking the journal tile keeps the tea house guide in a regular tab and restores Kyoto Journal to the tile.",
  async setup({ call, sleep }) {
    await call("activate_tab", { tab: "kyoto" });
    await sleep(750);
  },
  async act({ call, window, move, click, sleep, sidebar, input }) {
    const tab = "kyoto";
    await move(sidebar + 365, 480);
    await sleep(530);
    await call("tabs.navigate", { tab, url: url("teahouse") });
    await sleep(1040);
    const away = await call("tabs.get", { tab });
    assert.equal(away.url, url("teahouse"));
    assert.equal(away.pinned, "tile");
    const x = sidebar / 4;
    await move(x, 74, 700);
    await input({ type: "click", x, y: 74, mods: "cmd", native: true });
    await move(110, 279, 490);
    await sleep(760);
    const detached = await call("tabs.get", { tab });
    assert.equal(detached.pinned, null);
    assert.equal(detached.url, away.url);
    assert.ok(detached.active);
    const home = (await call("tabs.list", { window })).find(t => t.pinned === "tile" && t.pinnedUrl === url(tab));
    assert.equal(home?.url, url(tab));
    await click(x, 74);
    await move(sidebar + 210, 330, 590);
    await sleep(850);
    assert.equal((await call("windows.get", { window })).activeTab, home.id);
  },
};
