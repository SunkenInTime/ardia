import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, editorial, product } from "../workspaces.mjs";

export default {
  spaces: [engineering, editorial, product],
  chrome: CHROME_PRESETS.rightSidebar,
  settings: { sidebarTextSize: "default", sidebarTextContrast: "standard" },
  tileCheck: "skip",
  minMotion: 0.65,
  durationMin: 4,
  durationMax: 7,
  poster: 3.1,
  clipAlt: "In the right sidebar, the Infrastructure folder, tab titles and icons grow larger and gain contrast.",
  async act({ call, move, sleep, width, sidebar }) {
    const edge = width - sidebar - 24;
    await move(edge - 80, 180);
    await move(edge, 225, 710);
    for (const change of [{ sidebarTextSize: 16 }, { sidebarTextSize: 19 }, { sidebarTextContrast: "high" }]) {
      const { values } = await call("settings.set", { values: change });
      assert.deepEqual(values, change);
      await sleep(760);
    }
    await move(edge, 420, 790);
    await sleep(370);
    const { values } = await call("settings.set", { values: this.settings });
    assert.deepEqual(values, this.settings);
    await move(edge - 80, 180, 690);
    await sleep(370);
  },
};
