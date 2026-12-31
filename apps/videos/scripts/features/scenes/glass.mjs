import assert from "node:assert/strict";
import { CHROME_PRESETS, music, travel, studio } from "../workspaces.mjs";

export default {
  spaces: [music, travel, studio],
  chrome: CHROME_PRESETS.arcSidebar,
  settings: { interfaceStyle: "classic", glassTintAmount: 0.65 },
  tileCheck: "skip",
  minMotion: 0.25,
  durationMin: 4,
  durationMax: 7,
  poster: 2.5,
  clipAlt: "The address field and pinned tiles in Music switch from Classic to tinted Liquid Glass and back.",
  async act({ call, sleep, move, sidebar }) {
    await move(sidebar + 70, 260);
    await move(sidebar / 2, 68, 760);
    for (const interfaceStyle of ["glass", "classic"]) {
      const { values } = await call("settings.set", { values: { interfaceStyle } });
      assert.equal(values.interfaceStyle, interfaceStyle);
      await move(sidebar / 2, 119, 530);
      await sleep(610);
      await move(sidebar + 70, 260, 620);
      await sleep(510);
    }
  },
};
