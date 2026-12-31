import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, kitchen, research } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { apply } from "./cli-tabs.mjs";
import { waitForPage } from "./enter-destination.mjs";

const name = "Type studies";
const tabs = ["foundry", "identity"];

export default {
  spaces: [studio, kitchen, research],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { warnBeforeClosingTabGroup: false, showTabHoverMenu: false },
  tileCheck: "skip",
  minMotion: 0.4,
  poster: 3.2,
  clipAlt: "Recently Closed restores the Type studies folder with Type Foundry and Brand Kit together.",
  async setup({ call, instance }) {
    const [{ group }] = await apply(call, { op: "group.create", name, tabs, pinned: false, collapsed: false });
    return { group, instance };
  },
  async act(ctx) {
    const { call, window, group, move, sleep, sidebar, cut } = ctx;
    const groups = async () => (await call("workspace", { window, profile: studio.id })).windows[0].spaces[0].tabs;
    assert.ok((await groups()).some(row => row.id === group));
    await move(sidebar + 141, 370);
    await sleep(450);
    await move(110, 285, 650);
    await sleep(440);
    await apply(call, { op: "group.close", group });
    await sleep(970);
    assert.ok(!(await groups()).some(row => row.name === name));
    const entry = (await call("closed.list", { window })).find(row => row.kind === "group" && row.name === name);
    assert.equal(entry?.tabs, tabs.length);
    await move(105, 250, 470);
    await cut(async () => {
      const opened = await call("closed.restore", { window, id: entry.id });
      assert.equal(opened.tabs.length, tabs.length);
      const { activeTab } = await call("windows.get", { window });
      assert.ok(opened.tabs.includes(activeTab));
      const active = await call("tabs.get", { tab: activeTab });
      const key = tabs.find(id => url(id) === active.url);
      assert.ok(key);
      await waitForPage(ctx, key);
    });
    await move(105, 316, 570);
    await sleep(1050);
    const restored = (await groups()).find(row => row.type === "group" && row.name === name);
    assert.ok(restored);
    assert.deepEqual(restored.items.map(row => row.url).sort(), tabs.map(url).sort());
  },
};
