import assert from "node:assert/strict";
import { CHROME_PRESETS, research, product, studio } from "../workspaces.mjs";

export default {
  spaces: [research, product, studio],
  chrome: CHROME_PRESETS.compactBar,
  tileCheck: "skip",
  minMotion: 0.25,
  poster: 2.2,
  clipAlt: "The Research pins fold above the tab list, then expand again.",
  async act({ call, move, sleep, sidebar }) {
    const folded = async () => (await call("profiles.list")).find(space => space.id === research.id).pinnedCollapsed;
    assert.equal(await folded(), false);
    await move(sidebar + 135, 348);
    await move(104, 222, 620);
    await sleep(320);
    await move(43, 222, 430);
    await call("profiles.update", { profile: research.id, pinnedCollapsed: true });
    await sleep(960);
    assert.equal(await folded(), true);
    await move(79, 115, 560);
    await call("profiles.update", { profile: research.id, pinnedCollapsed: false });
    await sleep(720);
    assert.equal(await folded(), false);
    await move(sidebar + 110, 341, 630);
    await sleep(440);
  },
};
