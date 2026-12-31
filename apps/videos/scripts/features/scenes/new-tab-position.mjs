import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, engineering, music } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export default {
  spaces: [editorial, engineering, music],
  chrome: CHROME_PRESETS.rightSidebar,
  settings: { newTabPosition: "nextToCurrent", showTabHoverMenu: false },
  tileCheck: "skip",
  poster: 3.4,
  clipAlt: "Tea House Guide opens directly below Kyoto Journal, ahead of Print Archive.",
  async act({ call, window, move, sleep, width, sidebar }) {
    const order = async () => (await call("tabs.list", { window, profile: editorial.id })).filter(tab => !tab.pinned).map(tab => tab.id);
    const before = await order();
    assert.deepEqual(before.slice(0, 2), ["kyoto", "print"]);
    await move(width - sidebar - 157, 376);
    await sleep(580);
    await move(width - sidebar / 2, 362, 670);
    await sleep(610);
    const { tab } = await call("new_tab", { window, url: url("teahouse") });
    await move(width - sidebar / 2, 399, 510);
    await sleep(1210);
    assert.deepEqual(await order(), ["kyoto", tab, ...before.slice(1)]);
    assert.equal((await call("tabs.get", { tab })).active, true);
    await move(width - sidebar - 138, 371, 620);
    await sleep(740);
  },
};
