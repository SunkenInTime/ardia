import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, kitchen, research } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { waitForPage } from "./enter-destination.mjs";

export default {
  spaces: [{ ...travel, pages: travel.pages.filter(site => site.key !== "trails") }, kitchen, research],
  chrome: CHROME_PRESETS.arcSidebar,
  tileCheck: "skip",
  poster: 3.2,
  clipAlt: "The Madeira pin returns from Coastal Walks to its saved island guide.",
  async setup(ctx) {
    const { call, instance } = ctx;
    const result = await call("apply", { ops: [{ op: "tab.pin", tabs: ["madeira"], as: "row" }] });
    assert.ok(result.ok, JSON.stringify(result.error));
    assert.equal((await call("tabs.get", { tab: "madeira" })).pinnedUrl, url("madeira"));
    await call("tabs.navigate", { tab: "madeira", url: url("trails") });
    await waitForPage(ctx, "trails");
    return { instance };
  },
  async act(ctx) {
    const { call, move, sleep, sidebar, cut } = ctx;
    const tab = "madeira";
    await move(sidebar + 260, 480);
    await sleep(950);
    const away = await call("tabs.get", { tab });
    assert.equal(away.url, url("trails"));
    assert.equal(away.pinnedUrl, url("madeira"));
    await move(104, 225, 620);
    await sleep(500);
    await cut(async () => {
      await call("tabs.returnToPinnedUrl", { tab });
      await waitForPage(ctx, tab);
    });
    await move(sidebar + 146, 376, 650);
    await sleep(1300);
    assert.equal((await call("tabs.get", { tab })).url, url("madeira"));
  },
};
