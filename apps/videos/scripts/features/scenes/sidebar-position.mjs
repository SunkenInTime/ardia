import assert from "node:assert/strict";
import { CHROME_PRESETS, research, studio, product } from "../workspaces.mjs";

export default {
  spaces: [research, studio, product],
  chrome: CHROME_PRESETS.arcSidebar,
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 2.5,
  clipAlt: "The fern atlas stays open as the Research sidebar moves to the right edge and back to the left.",
  async act({ call, window, move, width, sidebar, sleep }) {
    await move(sidebar / 2, 490);
    await sleep(620);
    for (const [side, x] of [["right", width - sidebar / 2], ["left", sidebar / 2]]) {
      await move(width / 2, 460, 560);
      await call("settings.set", { values: { sidebarSide: side } });
      await sleep(440);
      const state = await call("windows.get", { window });
      assert.equal(state.sidebarSide, side);
      assert.equal(state.activeTab, "herbarium");
      await move(x, 490, 650);
      await sleep(650);
    }
  },
};
