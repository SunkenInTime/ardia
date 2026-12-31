import assert from "node:assert/strict";
import { CHROME_PRESETS, product, music, engineering } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { favicon } from "../icons.mjs";

export default {
  spaces: [product, music, engineering],
  chrome: CHROME_PRESETS.borderless,
  extraTabs: product.pages.slice(1, 3).map(({ key, title, icon }) => ({
    id: key + "-copy", profileId: product.id, url: url(key), title, favicon: favicon(icon),
  })),
  tileCheck: "skip",
  minMotion: 1.0,
  poster: 3.9,
  clipAlt: "Close Duplicate Tabs removes extra copies of Launch Notes and Metrics Board.",
  async act({ call, window, input, move, sleep, sidebar }) {
    const rows = async () => (await call("tabs.list", { window, profile: product.id })).filter(tab => !tab.pinned);
    const before = await rows();
    assert.equal(before.length, product.pages.length + 2);
    await move(sidebar + 169, 418);
    await sleep(520);
    await input({ type: "key", key: "cmd-l" });
    await sleep(430);
    for (const text of ["Close ", "Duplicate ", "Tabs"]) {
      await input({ type: "text", text });
      await sleep(370);
    }
    await sleep(630);
    await input({ type: "key", key: "enter" });
    await move(sidebar + 65, 359, 640);
    await sleep(1100);
    assert.deepEqual((await rows()).map(tab => tab.url).sort(), product.pages.map(page => url(page.key)).sort());
    await sleep(680);
  },
};
