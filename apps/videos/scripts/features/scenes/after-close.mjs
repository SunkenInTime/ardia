import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, research, studio } from "../workspaces.mjs";

export default {
  spaces: [travel, research, studio],
  chrome: CHROME_PRESETS.softGlow,
  settings: { afterClosingTab: "tabBelow", showTabHoverMenu: false },
  tileCheck: "skip",
  poster: 3.9,
  clipAlt: "Closing Coastal Walks selects Tide Table directly below it, skipping the previously active Madeira guide.",
  async setup({ call, sleep }) {
    for (const tab of ["tides", "trails", "madeira"]) {
      await call("activate_tab", { tab });
      await sleep(650);
    }
  },
  async act({ call, input, window, move, sleep, sidebar }) {
    const current = async () => (await call("windows.get", { window })).activeTab;
    assert.equal(await current(), "madeira");
    await move(sidebar + 180, 375);
    await sleep(650);
    await call("activate_tab", { tab: "trails" });
    await sleep(980);
    assert.equal(await current(), "trails");
    await move(106, 315, 660);
    await sleep(470);
    await input({ type: "key", key: "cmd-w" });
    await move(sidebar + 134, 371, 650);
    await sleep(1250);
    assert.equal(await current(), "tides");
    assert.ok(!(await call("tabs.list", { window })).some(row => row.id === "trails"));
  },
};
