import assert from "node:assert/strict";
import { CHROME_PRESETS, product, music, studio } from "../workspaces.mjs";
import { indigoVelvet } from "../themes.mjs";

export default {
  spaces: [{ ...product, theme: indigoVelvet }, music, studio],
  chrome: CHROME_PRESETS.arcSidebar,
  settings: { selectedTabGlow: "off", selectedTopApp: "ring", elementOutlines: true },
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 3.2,
  clipAlt: "The roadmap tab gains a glow, then the selected Inbox tile changes from a ring to a fill and an outline.",
  async setup({ call, sleep }) {
    for (const tab of ["inbox", "roadmap"]) {
      await call("activate_tab", { tab });
      await sleep(650);
    }
  },
  async act({ call, window, move, sleep, sidebar }) {
    const change = async values => assert.deepEqual((await call("settings.set", { values })).values, values);
    await move(sidebar + 56, 376);
    await sleep(620);
    await change({ selectedTabGlow: "full" });
    await sleep(730);
    await move(36, 116, 590);
    await call("activate_tab", { tab: "inbox" });
    await move(sidebar + 56, 135, 390);
    assert.equal((await call("windows.get", { window })).activeTab, "inbox");
    await sleep(600);
    for (const selectedTopApp of ["fill", "outline"]) {
      await change({ selectedTopApp });
      await sleep(920);
    }
    await call("activate_tab", { tab: "roadmap" });
    await move(sidebar + 56, 376, 610);
    assert.equal((await call("windows.get", { window })).activeTab, "roadmap");
    await sleep(360);
  },
};
