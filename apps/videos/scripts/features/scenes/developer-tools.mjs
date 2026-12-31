import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, engineering, music } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export default {
  spaces: [studio, engineering, music],
  chrome: CHROME_PRESETS.topToolbar,
  durationMin: 4,
  durationMax: 7,
  poster: 3.1,
  clipAlt: "Option–Command–I opens docked Developer Tools beside Form Studio, then F12 restores the full page.",
  async setup({ page, instance }) {
    const full = await page.eval("[innerWidth, innerHeight]");
    return { full, instance };
  },
  async act({ input, instance, full, width, height, move, sleep }) {
    const page = await instance.page(url("form"));
    try {
      await move(width - 440, height - 248);
      await sleep(620);
      await input({ type: "key", key: "alt-cmd-i" });
      await sleep(1630);
      const [w, h] = await page.eval("[innerWidth, innerHeight]");
      assert.ok(w < full[0] - 100 || h < full[1] - 100, "Developer Tools did not dock");
      await move(width - 265, 276, 770);
      await sleep(1150);
      await input({ type: "key", key: "f12" });
      await sleep(970);
      assert.deepEqual(await page.eval("[innerWidth, innerHeight]"), full);
      await move(width - 440, height - 248, 540);
    } finally {
      page.close();
    }
  },
};
