import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, travel, product } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { apply } from "./cli-tabs.mjs";

export default {
  spaces: [{ ...editorial, tiles: editorial.tiles.slice(0, 2) }, travel, product],
  chrome: CHROME_PRESETS.borderless,
  minMotion: 0.15,
  durationMin: 4,
  durationMax: 7,
  poster: 2.7,
  clipAlt: "A temporary Tea House Guide tab appears in the sidebar and closes after a background read. Kyoto Journal stays selected.",
  async setup({ instance }) {
    return { instance };
  },
  async act({ call, window, instance, move, sleep, sidebar }) {
    const before = await call("tabs.list", { window });
    await move(sidebar + 203, 470);
    await sleep(530);
    await move(120, 418, 560);
    const [{ tabs: [tab] }] = await apply(call, { op: "open", urls: [url("teahouse")], window, activate: false });
    assert.equal((await call("status")).activeTab, "kyoto");
    const guide = await instance.page(t => t.url === url("teahouse") && t.title === "Tea House Guide");
    try {
      const text = await guide.eval("document.querySelector('main').innerText");
      assert.match(text, /tea/i);
      await sleep(1370);
      await move(117, 365, 580);
      assert.equal((await call("tabs.get", { tab })).active, false);
    } finally {
      guide.close();
      await apply(call, { op: "tab.close", tabs: [tab] });
    }
    await sleep(570);
    assert.deepEqual((await call("tabs.list", { window })).map(t => t.id), before.map(t => t.id));
    assert.equal((await call("status")).activeTab, "kyoto");
    await move(sidebar + 203, 470, 570);
    await sleep(720);
  },
};
