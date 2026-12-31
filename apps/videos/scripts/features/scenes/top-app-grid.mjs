import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, product, research } from "../workspaces.mjs";
import { sidebarWidth } from "./sidebar-width.mjs";

export default {
  spaces: [editorial, product, research],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { balancedTopApps: true },
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 2.65,
  clipAlt: "Six Editorial tiles expand in two rows as the sidebar widens, then shrink back beside Kyoto Journal.",
  async act({ call, move, sleep }) {
    assert.equal((await call("settings.get", { keys: ["balancedTopApps"] })).balancedTopApps, true);
    const initial = await sidebarWidth(call);
    await move(120, 170);
    await sleep(440);
    await move(initial - 30, 120, 610);
    for (const width of [initial + 114, initial]) {
      const { values } = await call("settings.set", { values: { sidebarWidth: width } });
      assert.equal(values.sidebarWidth, width);
      await move(width - 30, 120, 780);
      await sleep(910);
      assert.equal(await sidebarWidth(call), width);
    }
    await move(420, 295, 570);
    await sleep(300);
  },
};
