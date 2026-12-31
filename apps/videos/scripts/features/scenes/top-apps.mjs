import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, product, travel } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export async function applyTabs(call, ...ops) {
  const result = await call("apply", { ops });
  assert.equal(result.ok, true, JSON.stringify(result.error));
}

export default {
  spaces: [studio, product, travel],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { showTabHoverMenu: false },
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 3.95,
  clipAlt: "Form Studio moves from the tab list into Top Apps and opens again from its new tile.",
  async setup({ call, sleep }) {
    await call("activate_tab", { tab: "foundry" });
    await sleep(750);
    await call("activate_tab", { tab: "form" });
  },
  async act({ call, move, sleep, sidebar, window }) {
    const tab = "form";
    assert.equal((await call("tabs.get", { tab })).pinned, null);
    await move(sidebar + 170, 330);
    await sleep(450);
    await move(107, 248, 610);
    await applyTabs(call, { op: "tab.pin", tabs: [tab], as: "tile" });
    await move(sidebar - 36, 74, 510);
    await sleep(730);
    const tile = await call("tabs.get", { tab });
    assert.equal(tile.pinned, "tile");
    assert.equal(tile.pinnedUrl, url(tab));
    await move(102, 248, 490);
    await call("activate_tab", { tab: "foundry" });
    await sleep(710);
    await move(sidebar - 36, 74, 500);
    await call("activate_tab", { tab });
    await move(sidebar + 130, 326, 610);
    await sleep(880);
    assert.equal((await call("windows.get", { window })).activeTab, tab);
  },
};
