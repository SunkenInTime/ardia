import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, research, kitchen } from "../workspaces.mjs";
import { mossOchre } from "../themes.mjs";

export default {
  spaces: [{ ...travel, theme: mossOchre }, research, kitchen],
  chrome: CHROME_PRESETS.borderless,
  settings: { pageFrame: 12 },
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 2.8,
  clipAlt: "The frame around the Madeira guide narrows until the page reaches the window edge, then returns to its original width.",
  async act({ call, move, sleep, sidebar, height }) {
    await move(sidebar + 120, height - 135);
    await move(sidebar + 22, height - 26, 780);
    for (const pageFrame of [8, 4, 0, 4, 8, this.settings.pageFrame]) {
      const { values } = await call("settings.set", { values: { pageFrame } });
      assert.equal(values.pageFrame, pageFrame);
      await sleep(pageFrame === 0 ? 1700 : 310);
    }
    await move(sidebar + 120, height - 135, 730);
    await sleep(580);
  },
};
