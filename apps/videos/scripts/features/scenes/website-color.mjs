import assert from "node:assert/strict";
import { CHROME_PRESETS, research, product, travel } from "../workspaces.mjs";

export default {
  spaces: [research, product, travel],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { extendWebsiteColor: false },
  tileCheck: "skip",
  minMotion: 0.5,
  durationMin: 4,
  durationMax: 7,
  poster: 2.2,
  clipAlt: "The toolbar picks up the fern atlas header’s green, then returns to its original color.",
  async setup({ page }) {
    const tinted = await page.eval(`(() => {
      const header = document.querySelector("header");
      header.style.backgroundColor = document.querySelector("svg g").getAttribute("fill");
      header.style.color = getComputedStyle(document.body).backgroundColor;
      return getComputedStyle(header).backgroundColor !== getComputedStyle(document.body).backgroundColor;
    })()`);
    assert.ok(tinted);
  },
  async act({ call, move, sleep, sidebar, width }) {
    const center = (width + sidebar) / 2;
    await move(center - 190, 200);
    await move(center, 73, 830);
    await sleep(220);
    for (const extendWebsiteColor of [true, false]) {
      const { values } = await call("settings.set", { values: { extendWebsiteColor } });
      assert.equal(values.extendWebsiteColor, extendWebsiteColor);
      await move(center + (extendWebsiteColor ? 204 : -190), extendWebsiteColor ? 73 : 200, 840);
      await sleep(1180);
    }
  },
};
