import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, music, product } from "../workspaces.mjs";
import { indigoVelvet } from "../themes.mjs";

export default {
  spaces: [{ ...travel, theme: indigoVelvet }, music, product],
  chrome: CHROME_PRESETS.compactBar,
  settings: { tabStripMode: "simple" },
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 2.7,
  clipAlt: "The Travel sidebar becomes a horizontal row, Coastal Walks opens, then the tabs return to the sidebar.",
  async setup({ call, sleep }) {
    await call("activate_tab", { tab: "trails" });
    await sleep(700);
    await call("activate_tab", { tab: "madeira" });
  },
  async act({ call, window, move, sleep, input, width }) {
    const state = () => call("windows.get", { window });
    const toggle = () => input({ type: "key", key: "cmd-shift-s" });
    await move(390, 390);
    await sleep(650);
    await toggle();
    await sleep(820);
    assert.equal((await state()).layout, "top");
    await move(Math.round(width * 0.59), 62, 660);
    await call("activate_tab", { tab: "trails" });
    await sleep(1050);
    await move(540, 325, 590);
    await toggle();
    await sleep(1120);
    const after = await state();
    assert.equal(after.layout, "sidebar");
    assert.equal(after.activeTab, "trails");
  },
};
