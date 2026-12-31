import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, studio, research } from "../workspaces.mjs";

const cycle = [studio, research, travel];
export default {
  spaces: [travel, studio, research],
  chrome: CHROME_PRESETS.arcSidebar,
  poster: 2,
  async setup({ call, window, sleep }) {
    for (const { id: profile } of cycle) {
      await call("windows.switchProfile", { window, profile });
      await sleep(900);
    }
  },
  async act({ call, window, sleep, move, click, sidebar, height }) {
    const center = sidebar / 2;
    const rest = [center - 24, height - 108];
    await move(...rest);
    await sleep(350);
    for (const space of cycle) {
      const x = center + (this.spaces.indexOf(space) - (this.spaces.length - 1) / 2) * 12;
      await click(x, height - 22);
      await move(...rest, 350);
      await sleep(950);
      assert.equal((await call("windows.get", { window })).profile, space.id);
    }
  },
};
