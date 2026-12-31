import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, product, editorial } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export default {
  spaces: [{ ...travel, pages: travel.pages.filter(site => site.key !== "trails") }, product, editorial],
  chrome: CHROME_PRESETS.borderless,
  settings: { peekButtons: "top" },
  durationMin: 4,
  durationMax: 7,
  minMotion: 0.05,
  poster: 2.6,
  clipAlt: "The controls on a Coastal Walks preview move from the title bar to the left side of the card, then to the right.",
  async setup({ call, sleep, instance, height, sidebar, width }) {
    const { tab } = await call("peek.open", { tab: "madeira", url: url("trails") });
    await sleep(1200);
    const preview = await instance.page(url("trails"));
    try {
      const [w, h] = await preview.eval("[innerWidth, innerHeight]");
      const inset = this.chrome.pageFrame;
      const center = (width + sidebar - inset) / 2;
      const edge = w / 2 + inset + 22;
      return { tab, left: Math.round(center - edge), right: Math.round(center + edge), y: Math.round((height - h - inset) / 2) };
    } finally {
      preview.close();
    }
  },
  async act({ call, sleep, move, left, right, y, tab }) {
    await move(right - 70, y);
    await sleep(830);
    for (const [peekButtons, x] of [["left", left], ["right", right]]) {
      await call("settings.set", { values: { peekButtons } });
      await move(x, y + 36, 890);
      await sleep(390);
      await move(x, y + 72, 360);
      await sleep(710);
      assert.equal((await call("settings.get", { keys: ["peekButtons"] })).peekButtons, peekButtons);
      assert.equal((await call("peek.list"))[0].tab, tab);
    }
  },
};
