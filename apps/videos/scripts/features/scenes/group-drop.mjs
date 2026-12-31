import assert from "node:assert/strict";
import { CHROME_PRESETS, kitchen, editorial, music } from "../workspaces.mjs";

export default {
  spaces: [kitchen, editorial, music],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { tabHold: "group", showTabHoverMenu: false },
  tileCheck: "skip",
  minMotion: 0.22,
  poster: 3.2,
  clipAlt: "Market Notes drops onto Pantry Index and the two pages form a group.",
  async act({ call, move, drag, sleep, sidebar }) {
    const tab = "market";
    assert.equal((await call("tabs.get", { tab })).group, null);
    await move(sidebar + 154, 458);
    await sleep(390);
    await move(102, 357, 640);
    await drag(111, 283, 600, 430);
    await sleep(820);
    const grouped = await call("tabs.get", { tab });
    assert.ok(grouped.group);
    assert.equal((await call("tabs.get", { tab: "pantry" })).group, grouped.group);
    await move(sidebar + 115, 391, 680);
    await sleep(1100);
  },
};
