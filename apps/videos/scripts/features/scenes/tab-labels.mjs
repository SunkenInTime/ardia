import assert from "node:assert/strict";
import { CHROME_PRESETS, kitchen, travel, engineering } from "../workspaces.mjs";
import { mossOchre } from "../themes.mjs";

export default {
  spaces: [{ ...kitchen, theme: mossOchre }, travel, engineering],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { showTabHoverMenu: false },
  minMotion: 0.1,
  poster: 3.6,
  clipAlt: "The Sourdough Timing tab gets the shorter name Weekend loaf.",
  async act({ call, input, move, sleep, sidebar }) {
    const row = () => call("tabs.get", { tab: "bread" });
    assert.equal((await row()).customTitle, null);
    await move(sidebar + 176, 358);
    await sleep(380);
    await move(98, 247, 610);
    await input({ type: "click", x: 98, y: 247, clicks: 2, native: true });
    await sleep(450);
    await input({ type: "key", key: "cmd-a" });
    for (const text of "Weekend loaf") {
      await input({ type: "text", text });
      await sleep(95);
    }
    await sleep(550);
    await input({ type: "key", key: "enter" });
    await move(sidebar + 124, 340, 610);
    await sleep(1020);
    assert.equal((await row()).customTitle, "Weekend loaf");
  },
};
