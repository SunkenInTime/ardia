import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, music, studio } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";
import { scrollSettings } from "./filter-lists.mjs";

export default settingsScene({
  spaces: [travel, music, studio],
  chrome: CHROME_PRESETS.borderless,
  pane: "sites",
  poster: 4.1,
  clipAlt: "The Madeira entry opens in Site settings. Scrolling past permissions reveals Clear Site Data for that site alone.",
  async setup({ call, page }) {
    const origin = await page.eval("location.origin");
    const site = { profile: travel.id, origin };
    await call("sites.set", { ...site, type: "sound", value: "block" });
    const origins = await call("sites.origins", { profile: site.profile });
    assert.ok(origins.some(value => new URL(value).origin === origin));
    return { site };
  },
  async act({ call, site, width, height, click, input, move, sleep }) {
    const x = Math.round(width * 0.58);
    await move(x, 283, 630);
    await sleep(280);
    await click(x, 283);
    await sleep(850);
    await scrollSettings(input, sleep, x, 327, [-65, -150, -200, -240, -230, -170, -115, -80, 0]);
    await move(width - 115, height - 60, 720);
    await sleep(1340);
    assert.equal((await call("sites.get", site)).sound.value, "block");
  },
});
