import assert from "node:assert/strict";
import { CHROME_PRESETS, music, kitchen, product } from "../workspaces.mjs";

export default {
  spaces: [music, kitchen, product],
  chrome: CHROME_PRESETS.rightSidebar,
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  minMotion: 0.15,
  poster: 2.2,
  clipAlt: "The focus ring moves from Liner Notes to Vinyl Index and back as the active pane changes.",
  async setup({ call, window, sleep }) {
    const split = await call("splits.create", { tabs: ["liner", "vinyl"], orientation: "horizontal" });
    assert.deepEqual(split.tabs, ["liner", "vinyl"]);
    await sleep(950);
    const current = await call("windows.get", { window });
    assert.equal(current.activeTab, "liner");
    return { sidebarSide: current.sidebarSide };
  },
  async act({ call, window, move, sleep, width, height, sidebar, sidebarSide }) {
    const inset = sidebarSide === "right" ? 0 : sidebar;
    const column = (width - sidebar) / 4;
    const center = pane => Math.round(inset + (2 * pane + 1) * column);
    const y = Math.round(height * 0.52);
    await move(center(0), y);
    await sleep(770);
    await move(center(1), y - 105, 620);
    await call("activate_tab", { tab: "vinyl" });
    await sleep(1240);
    assert.equal((await call("windows.get", { window })).activeTab, "vinyl");
    await move(center(0), y + 75, 620);
    await call("activate_tab", { tab: "liner" });
    await sleep(1550);
    assert.equal((await call("windows.get", { window })).activeTab, "liner");
    assert.deepEqual((await call("splits.list", { window }))[0].tabs, ["liner", "vinyl"]);
  },
};
