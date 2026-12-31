import assert from "node:assert/strict";
import { CHROME_PRESETS, kitchen, research, editorial } from "../workspaces.mjs";

export default {
  spaces: [kitchen, research, editorial],
  chrome: CHROME_PRESETS.compactBar,
  settings: { compactToolbar: false },
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 2.3,
  clipAlt: "The toolbar gets shorter above a baking schedule, revealing more of the recipe while the controls stay put.",
  async setup({ page, instance }) {
    return { instance, original: await page.eval("innerHeight"), url: await page.eval("location.href") };
  },
  async act({ call, instance, url, original, move, sleep, sidebar }) {
    const page = await instance.page(url);
    try {
      await move(sidebar + 123, 140);
      await move(sidebar + 123, 53, 780);
      await sleep(250);
      for (const compactToolbar of [true, false]) {
        const { values } = await call("settings.set", { values: { compactToolbar } });
        assert.equal(values.compactToolbar, compactToolbar);
        await sleep(850);
        const height = await page.eval("innerHeight");
        if (compactToolbar) assert.ok(height > original);
        else assert.equal(height, original);
        await sleep(1160);
      }
    } finally {
      page.close();
    }
  },
};
