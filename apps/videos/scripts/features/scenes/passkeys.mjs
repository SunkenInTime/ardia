import assert from "node:assert/strict";
import { CHROME_PRESETS, research, travel, editorial } from "../workspaces.mjs";
import { mossOchre } from "../themes.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";
import { scrollSettings } from "./filter-lists.mjs";

export default settingsScene({
  spaces: [{ ...research, theme: mossOchre }, travel, editorial],
  chrome: CHROME_PRESETS.compactBar,
  pane: "webEngine",
  minMotion: 0.3,
  poster: 4,
  clipAlt: "How engines differ opens in Advanced settings, showing the Mac’s passkey access status.",
  async act({ call, input, width, height, move, click, sleep }) {
    const x = Math.round(width * 0.61);
    const y = Math.round(height / 2);
    await move(x, y, 540);
    await scrollSettings(input, sleep, x, y, [-90, -130, -170, -170, 0]);
    await sleep(570);
    await click(x, height - 67);
    await sleep(710);
    await move(x + 90, y, 540);
    await sleep(1400);
    assert.equal((await call("status")).activeTab, "herbarium");
  },
});
