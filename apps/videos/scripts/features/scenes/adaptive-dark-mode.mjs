import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, research, kitchen } from "../workspaces.mjs";
import { kyoto } from "../kyoto.mjs";

export default {
  spaces: [editorial, research, kitchen],
  chrome: CHROME_PRESETS.compactBar,
  settings: { adaptiveDarkMode: false, extendWebsiteColor: true },
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 2.5,
  clipAlt: "Night Shade darkens the cream Kyoto Journal page and toolbar, keeping the sunset illustration in view.",
  async setup({ page }) {
    const [ink, paper] = kyoto.palette;
    const color = await page.eval(`(() => {
      Object.assign(document.body.style, { background: "${paper}", color: "${ink}", colorScheme: "normal" });
      document.querySelector("a").style.color = "inherit";
      return getComputedStyle(document.body).colorScheme;
    })()`);
    assert.equal(color, "normal");
  },
  async act({ call, move, sleep, width, height }) {
    await move(width - 100, 192);
    await sleep(1040);
    for (const adaptiveDarkMode of [true, false]) {
      const { values } = await call("settings.set", { values: { adaptiveDarkMode } });
      assert.equal(values.adaptiveDarkMode, adaptiveDarkMode);
      await move(width - 100, adaptiveDarkMode ? height - 120 : 192, 870);
      await sleep(1280);
    }
  },
};
