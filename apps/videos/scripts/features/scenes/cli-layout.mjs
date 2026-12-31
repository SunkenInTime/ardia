import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, product, travel } from "../workspaces.mjs";
import { apply } from "./cli-tabs.mjs";

export default {
  spaces: [engineering, product, travel],
  chrome: CHROME_PRESETS.compactBar,
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 4.05,
  async setup({ call, sleep }) {
    for (const tab of ["systems", "core"]) {
      await call("activate_tab", { tab });
      await sleep(600);
    }
  },
  clipAlt: "A batch builds nested Release and Checks groups, then the API guide and architecture diagram open side by side.",
  async act({ call, window, move, sleep, sidebar, width }) {
    await move(sidebar + 225, 480);
    await sleep(470);
    await move(106, 320, 580);
    const [release, checks] = await apply(call,
      { op: "group.create", tabs: ["release"], name: "Release", color: "blue" },
      { op: "group.create", tabs: ["traces", "schema"], name: "Checks", parent: "$0" },
    );
    const tree = await call("workspace", { window, profile: engineering.id });
    const group = tree.windows[0].spaces[0].pinned.find(item => item.id === release.group);
    assert.ok(group?.items.some(item => item.id === checks.group && item.parent === group.id));
    await sleep(850);
    const tabs = ["core", "systems"];
    const split = await call("splits.create", { tabs, orientation: "horizontal" });
    assert.deepEqual(split.tabs, tabs);
    await move(Math.round((width + sidebar) / 2), 420, 810);
    await sleep(820);
    const resized = await call("splits.resize", { split: split.id, sizes: [43, 57] });
    assert.ok(resized.panes[1].size > 0.55);
    await move(width - 289, 375, 640);
    await sleep(1070);
  },
};
