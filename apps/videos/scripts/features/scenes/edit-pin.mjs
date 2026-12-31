import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, engineering, studio } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { waitForPage } from "./enter-destination.mjs";

export default {
  spaces: [{ ...editorial, tiles: editorial.tiles.slice(0, 3) }, engineering, studio],
  chrome: CHROME_PRESETS.softGlow,
  tileCheck: "skip",
  minMotion: 0.15,
  poster: 2.1,
  clipAlt: "The Kyoto Journal pin adopts Tea House Guide as its saved address.",
  async setup(ctx) {
    const { call } = ctx;
    const result = await call("apply", { ops: [{ op: "tab.pin", tabs: ["kyoto"], as: "row" }] });
    assert.ok(result.ok, JSON.stringify(result.error));
    await call("tabs.navigate", { tab: "kyoto", url: url("teahouse") });
    await waitForPage(ctx, "teahouse");
  },
  async act({ call, move, sleep, sidebar }) {
    const tab = "kyoto";
    await move(sidebar + 310, 354);
    await sleep(750);
    const before = await call("tabs.get", { tab });
    assert.equal(before.url, url("teahouse"));
    assert.equal(before.pinnedUrl, url("kyoto"));
    await move(96, 262, 720);
    await sleep(1250);
    await call("tabs.setPinnedUrl", { tab });
    await sleep(740);
    const after = await call("tabs.get", { tab });
    assert.equal(after.pinnedUrl, before.url);
    assert.equal(after.pinned, "row");
    await move(sidebar + 130, 366, 580);
    await sleep(560);
  },
};
