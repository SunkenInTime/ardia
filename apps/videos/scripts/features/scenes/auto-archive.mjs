import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, product, travel } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { favicon } from "../icons.mjs";

export default {
  spaces: [editorial, product, travel],
  chrome: CHROME_PRESETS.borderless,
  settings: { cleanUpInactiveTabsAfterMinutes: null },
  extraTabs: [
    { id: "back-issue", profileId: editorial.id, url: url("print") + "#may", title: "May issue", favicon: favicon("layers") },
    { id: "old-proof", profileId: editorial.id, url: url("proofs") + "#proof", title: "First proof", favicon: favicon("grid") },
  ],
  tileCheck: "skip",
  minMotion: 0.05,
  poster: 3.7,
  clipAlt: "Two inactive story tabs disappear automatically while Kyoto Journal stays open.",
  async act({ call, move, sleep, window, sidebar }) {
    const rows = () => call("tabs.list", { window, profile: editorial.id });
    const before = await rows();
    assert.ok(this.extraTabs.every(old => before.some(tab => tab.id === old.id)));
    await move(sidebar + 320, 518);
    await sleep(750);
    await move(sidebar + 106, 458, 790);
    await sleep(560);
    const settings = await call("settings.set", { values: { cleanUpInactiveTabsAfterMinutes: 1440 } });
    assert.equal(settings.values.cleanUpInactiveTabsAfterMinutes, 1440);
    await sleep(1340);
    const after = await rows();
    assert.deepEqual(before.filter(tab => !after.some(row => row.id === tab.id)).map(tab => tab.id).sort(), ["back-issue", "old-proof"]);
    assert.equal(after.find(row => row.active)?.id, "kyoto");
    await move(sidebar + 291, 385, 640);
    await sleep(890);
  },
};
