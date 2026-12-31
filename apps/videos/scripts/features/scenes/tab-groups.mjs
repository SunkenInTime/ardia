import assert from "node:assert/strict";
import { CHROME_PRESETS, product, travel, engineering } from "../workspaces.mjs";

export default {
  spaces: [{ ...product, tiles: product.tiles.slice(0, 3) }, travel, engineering],
  chrome: CHROME_PRESETS.rightSidebar,
  settings: { showTabHoverMenu: false },
  tileCheck: "skip",
  minMotion: 0.25,
  poster: 2.3,
  clipAlt: "Launch Notes and Metrics Board form a blue Launch group that folds to one row.",
  async act({ call, move, sleep, window, width, sidebar }) {
    const x = width - sidebar / 2;
    await move(width - sidebar - 128, 417);
    await move(x, 320, 650);
    await sleep(460);
    const tabs = ["launch", "metrics"];
    const made = await call("apply", { ops: [{ op: "group.create", tabs, name: "Launch", color: "blue", pinned: false, collapsed: false }] });
    assert.ok(made.ok, JSON.stringify(made.error));
    const group = made.results[0].group;
    const members = (await call("tabs.list", { window })).filter(tab => tab.group === group);
    assert.deepEqual(members.map(tab => tab.id).sort(), tabs);
    await move(x, 390, 560);
    await sleep(980);
    await move(x, 319, 490);
    const folded = await call("apply", { ops: [{ op: "group.update", group, collapsed: true }] });
    assert.ok(folded.ok, JSON.stringify(folded.error));
    await sleep(820);
    const { windows } = await call("workspace", { window, profile: product.id });
    assert.equal(windows[0].spaces[0].tabs.find(item => item.id === group)?.collapsed, true);
    await move(width - sidebar - 132, 372, 570);
    await sleep(410);
  },
};
