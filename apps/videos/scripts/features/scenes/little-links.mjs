import assert from "node:assert/strict";
import { CHROME_PRESETS, research, music, studio } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { littleScene } from "./little-ardia.mjs";

export default littleScene({
  spaces: [research, music, studio],
  chrome: CHROME_PRESETS.compactBar,
  settings: { openLinksInLittleArdia: true, littleArdiaSize: [1056, 660] },
  page: "madeira",
  external: true,
  poster: 3.1,
  clipAlt: "A Madeira link from outside Ardia opens in a small window. Its coastal walks link leads to a trail map in the same window.",
  async prepare(instance, address) {
    const page = await instance.page(address);
    try {
      const [x, y, w, h] = await page.eval(`(() => {
        const r = document.querySelector("a").getBoundingClientRect();
        return [Math.round(r.x + r.width / 2), Math.round(r.y + r.height / 2), innerWidth, innerHeight];
      })()`);
      assert.ok(y > 0 && y < h);
      return { link: { x, y }, w, h };
    } finally {
      page.close();
    }
  },
  async act({ call, move, sleep, window, main, tab, width, height, before, link, w, h }) {
    const inset = Math.round((width - w) / 2);
    await move(Math.round(width / 2), 150);
    await sleep(600);
    await move(inset + link.x, height - h - inset + link.y, 820);
    await sleep(410);
    await call("tabs.click", { tab, ...link });
    await sleep(1250);
    assert.equal((await call("tabs.get", { tab })).url, url("trails"));
    await move(Math.round(width * 0.65), Math.round(height * 0.5), 930);
    await sleep(1040);
    assert.equal((await call("windows.get", { window })).activeTab, tab);
    const after = await call("windows.get", { window: main });
    assert.equal(after.activeTab, before.activeTab);
    assert.equal(after.tabs, before.tabs);
  },
});
