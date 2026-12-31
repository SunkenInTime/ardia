import assert from "node:assert/strict";
import { CHROME_PRESETS, product, engineering, travel } from "../workspaces.mjs";

const tabs = ["roadmap", "launch"];

export default {
  spaces: [product, engineering, travel],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { showTabHoverMenu: false },
  durationMin: 4,
  durationMax: 7,
  poster: 2.25,
  clipAlt: "Q4 Roadmap and Launch Notes move together into the pinned rows. After a visit to Metrics Board, the pair returns in one split.",
  async setup({ call, sleep }) {
    await call("activate_tab", { tab: "metrics" });
    await sleep(650);
    await call("activate_tab", { tab: "roadmap" });
    const split = await call("splits.create", { tabs });
    assert.deepEqual(split.tabs, tabs);
    await sleep(950);
    return { split: split.id };
  },
  async act({ call, move, sleep, split, sidebar, window }) {
    await move(sidebar + 215, 355);
    await sleep(430);
    await move(107, 246, 570);
    const result = await call("apply", { ops: [{ op: "tab.pin", tabs: ["roadmap"], as: "row" }] });
    assert.ok(result.ok, JSON.stringify(result.error));
    await move(107, 194, 450);
    await sleep(1060);
    for (const tab of tabs) {
      const row = await call("tabs.get", { tab });
      assert.equal(row.pinned, "row");
      assert.equal(row.split, split);
    }
    await call("activate_tab", { tab: "metrics" });
    await sleep(1100);
    assert.equal((await call("windows.get", { window })).activeTab, "metrics");
    await call("activate_tab", { tab: "roadmap" });
    await move(sidebar + 250, 330, 660);
    await sleep(1100);
    assert.equal((await call("windows.get", { window })).activeTab, "roadmap");
    assert.deepEqual((await call("splits.list"))[0].tabs, tabs);
  },
};
