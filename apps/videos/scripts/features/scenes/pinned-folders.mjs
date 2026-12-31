import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, research, travel } from "../workspaces.mjs";

export default {
  spaces: [studio, research, travel],
  chrome: CHROME_PRESETS.arcSidebar,
  settings: { showTabHoverMenu: false },
  tileCheck: "skip",
  minMotion: 0.25,
  poster: 3,
  clipAlt: "The References folder moves above the divider with Type Foundry and Motion Archive inside.",
  async setup({ call }) {
    const made = await call("apply", { ops: [{
      op: "group.create", tabs: ["foundry", "motion"], name: "References", pinned: false, collapsed: false,
    }] });
    assert.ok(made.ok, JSON.stringify(made.error));
    return { group: made.results[0].group };
  },
  async act({ call, move, sleep, window, sidebar, group }) {
    const space = async () => (await call("workspace", { window, profile: studio.id })).windows[0].spaces[0];
    assert.ok((await space()).tabs.some(row => row.id === group));
    await move(sidebar + 142, 410);
    await sleep(460);
    await move(117, 319, 620);
    await sleep(510);
    const moved = await call("apply", { ops: [{ op: "group.move", group, pinned: true }] });
    assert.ok(moved.ok, JSON.stringify(moved.error));
    await move(104, 215, 610);
    await sleep(1090);
    const folder = (await space()).pinned.find(row => row.id === group);
    assert.equal(folder.pinned, true);
    assert.deepEqual(folder.items.map(item => item.id), ["foundry", "motion"]);
    await move(sidebar + 111, 375, 640);
    await sleep(860);
  },
};
