import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, product, music } from "../workspaces.mjs";
import { commandScene, warmTabs } from "./command-bar.mjs";

export default commandScene({
  spaces: [engineering, product, music],
  chrome: CHROME_PRESETS.topToolbar,
  tileCheck: "skip",
  settings: { fadeUnloadedTabs: true, strikeSleepingTabs: false, showTabHoverMenu: false },
  poster: 2.65,
  clipAlt: "The Systems tab fades as it goes to sleep. Selecting it brings the page back and restores its title.",
  async setup(ctx) {
    await warmTabs(ctx, "systems", "core");
  },
  async act({ call, move, click, sleep, sidebar, state }) {
    const page = async () => (await call("tabs.get", { tab: "systems" })).page;
    assert.equal(await page(), "loaded");
    await move(sidebar / 2, 283, 620);
    await sleep(480);
    const result = await call("apply", { ops: [{ op: "tab.sleep", tabs: ["systems"] }] });
    assert.equal(result.ok, true);
    assert.equal(result.results[0].outcomes.systems, "asleep");
    await move(sidebar + 110, 325, 520);
    await sleep(1220);
    assert.equal(await page(), "asleep");
    await click(sidebar / 2, 283);
    await sleep(1350);
    assert.equal((await state()).activeTab, "systems");
    assert.equal(await page(), "loaded");
  },
});
