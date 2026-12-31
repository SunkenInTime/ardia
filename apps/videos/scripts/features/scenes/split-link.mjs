import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, research, studio } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export default {
  spaces: [{ ...travel, pages: travel.pages.filter(site => site.key !== "trails") }, research, studio],
  chrome: CHROME_PRESETS.arcSidebar,
  settings: { splitLinkModifier: "altShift" },
  durationMin: 4,
  durationMax: 7,
  poster: 3.1,
  clipAlt: "Option-Shift-clicking Explore coastal walks opens a trail map to the right of the Madeira guide.",
  async setup({ page, sidebar, height }) {
    const [x, y, h] = await page.eval(`(() => {
      const r = document.querySelector("a").getBoundingClientRect();
      return [Math.round(r.x + r.width / 2), Math.round(r.y + r.height / 2), innerHeight];
    })()`);
    assert.ok(y > 0 && y < h);
    return { link: { x, y }, target: [sidebar + x, y + Math.round((height - h) / 2)] };
  },
  async act({ call, move, sleep, link, target, sidebar, width, height }) {
    await move(sidebar + 280, 365);
    await sleep(450);
    await move(...target, 830);
    await sleep(350);
    await call("tabs.click", { tab: "madeira", ...link, modifiers: 9 });
    await sleep(1150);
    const [split] = await call("splits.list");
    assert.equal(split?.tabs[0], "madeira");
    assert.equal(split.tabs.length, 2);
    assert.equal((await call("tabs.get", { tab: split.tabs[1] })).url, url("trails"));
    await move(width - 210, Math.round(height * 0.35), 920);
    await sleep(1350);
  },
};
