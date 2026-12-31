import assert from "node:assert/strict";
import { CHROME_PRESETS, music, product, editorial } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export default {
  spaces: [music, product, editorial].map(space => ({ ...space, icon: undefined })),
  chrome: CHROME_PRESETS.softGlow,
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  settings: { addressBarButtons: "always" },
  poster: 3.85,
  clipAlt: "Site Controls shows Block Ads & Trackers on for Liner Notes, then off for that site while blocking stays on elsewhere.",
  async act({ call, move, click, sidebar, sleep, input }) {
    const site = new URL(url("liner")).hostname;
    const before = await call("sites.adBlocker");
    assert.ok(before.enabled && !before.allowedSites.includes(site));
    await move(sidebar + 260, 390);
    await sleep(480);
    await click(26, 63);
    await sleep(1100);
    await input({ type: "key", key: "escape" });
    await sleep(320);
    const allowed = await call("sites.allowAds", { site });
    assert.ok(allowed.trusted && allowed.enabled);
    assert.ok(allowed.allowedSites.includes(site));
    await click(26, 63);
    await sleep(820);
    await move(sidebar + 222, 239, 610);
    await sleep(1300);
    const restored = await call("sites.blockAds", { site });
    assert.equal(restored.trusted, false);
    assert.deepEqual(restored.allowedSites, before.allowedSites);
  },
};
