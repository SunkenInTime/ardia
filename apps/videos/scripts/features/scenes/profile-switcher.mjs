import assert from "node:assert/strict";
import { CHROME_PRESETS, music, research, travel } from "../workspaces.mjs";
import { warmProfiles } from "./profile-swipe.mjs";

export default {
  spaces: [{ ...music, icon: "🎧" }, { ...research, icon: "🌿" }, { ...travel, icon: "⛵" }],
  chrome: CHROME_PRESETS.borderless,
  tileCheck: "switch",
  durationMin: 4,
  durationMax: 7,
  poster: 3.7,
  clipAlt: "The leaf and sailboat icons switch from Music to Research and then Travel, each with its own page and sidebar.",
  async setup(ctx) {
    await warmProfiles(ctx, travel, research, music);
  },
  async act({ call, window, sidebar, height, move, click, sleep }) {
    const center = sidebar / 2;
    await move(center - 26, height - 110);
    await sleep(380);
    for (const [offset, space] of [[0, research], [26, travel]]) {
      await click(center + offset, height - 22);
      await move(center + offset, height - 86, 330);
      await sleep(1250);
      assert.equal((await call("windows.get", { window })).profile, space.id);
    }
    await move(sidebar + 96, height - 250, 570);
    await sleep(380);
  },
};
