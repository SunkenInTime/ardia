import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, product, research } from "../workspaces.mjs";

const path = "/reference/v1/events?limit=20";

export default {
  spaces: [engineering, product, research],
  chrome: CHROME_PRESETS.compactBar,
  settings: { showFullUrl: false },
  tileCheck: "skip",
  minMotion: 0.05,
  durationMin: 4,
  durationMax: 7,
  poster: 2.3,
  clipAlt: "The API address expands from the host name to include the events path and query while the pointer stays off the field.",
  async setup({ page }) {
    assert.equal(await page.eval(`history.replaceState(null, "", "${path}"); location.pathname + location.search`), path);
  },
  async act({ call, sleep, move, width, sidebar, window }) {
    const center = (width + sidebar) / 2;
    const { activeTab } = await call("windows.get", { window });
    const { url } = await call("tabs.get", { tab: activeTab });
    assert.ok(url.endsWith(path), url);
    await move(center - 148, 165);
    await move(center - 100, 62, 820);
    await sleep(270);
    for (const showFullUrl of [true, false]) {
      const { values } = await call("settings.set", { values: { showFullUrl } });
      assert.equal(values.showFullUrl, showFullUrl);
      await move(center + (showFullUrl ? 130 : -148), showFullUrl ? 62 : 165, 850);
      await sleep(1150);
    }
  },
};
