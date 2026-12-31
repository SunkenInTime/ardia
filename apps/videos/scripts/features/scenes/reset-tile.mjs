import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, engineering, studio } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { waitForPage } from "./enter-destination.mjs";

const island = { ...travel, tiles: [travel.pages[0], travel.tiles[2]], pages: travel.pages.slice(2) };

export default {
  spaces: [island, engineering, studio],
  chrome: CHROME_PRESETS.borderless,
  settings: { showTabHoverMenu: false },
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 3.2,
  clipAlt: "A double-click on the Madeira tile returns from Coastal Walks to the island guide.",
  async setup(ctx) {
    const { call, instance } = ctx;
    await call("activate_tab", { tab: "madeira" });
    await waitForPage(ctx, "madeira");
    await call("tabs.navigate", { tab: "madeira", url: url("trails") });
    await waitForPage(ctx, "trails");
    return { instance };
  },
  async act(ctx) {
    const { call, input, move, sleep, sidebar, cut } = ctx;
    const tab = "madeira";
    await move(sidebar + 430, 480);
    await sleep(950);
    const away = await call("tabs.get", { tab });
    assert.equal(away.url, url("trails"));
    assert.equal(away.pinnedUrl, url(tab));
    const x = sidebar / 4;
    await move(x, 104, 770);
    await sleep(570);
    await cut(async () => {
      await input({ type: "click", x, y: 104, native: true, clicks: 2 });
      await waitForPage(ctx, tab);
    });
    await move(sidebar + 205, 280, 650);
    await sleep(1480);
    const home = await call("tabs.get", { tab });
    assert.equal(home.url, url(tab));
    assert.equal(home.pinned, "tile");
  },
};
