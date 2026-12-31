import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, music, kitchen } from "../workspaces.mjs";
import { indigoVelvet } from "../themes.mjs";
import { url } from "../seed.mjs";
import { favicon } from "../icons.mjs";

export default {
  spaces: [{ ...studio, theme: indigoVelvet }, music, kitchen],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { tidyTabs: true, showClearButton: true },
  extraTabs: [
    { id: "specimen", profileId: studio.id, url: url("foundry") + "#specimen", title: "Specimen", favicon: favicon("type") },
    { id: "weights", profileId: studio.id, url: url("foundry") + "#weights", title: "Font weights", favicon: favicon("type") },
    { id: "reels", profileId: studio.id, url: url("motion") + "#reels", title: "Showreels", favicon: favicon("play") },
  ],
  tileCheck: "skip",
  minMotion: 0.25,
  poster: 3.6,
  clipAlt: "Tidy gathers three Type Foundry pages and two Motion Archive pages into separate site groups.",
  async act({ call, window, move, click, sleep, sidebar }) {
    const rows = () => call("tabs.list", { window, profile: studio.id });
    const before = await rows();
    assert.equal(before.filter(row => !row.pinned && !row.group).length, 8);
    await move(sidebar + 138, 418);
    await sleep(580);
    await move(95, 184, 670);
    await sleep(410);
    await click(sidebar - 94, 184);
    await move(sidebar + 96, 329, 570);
    await sleep(1180);
    const after = await rows();
    const group = id => after.find(row => row.id === id).group;
    assert.ok(group("foundry") && group("motion"));
    assert.notEqual(group("foundry"), group("motion"));
    assert.equal(group("specimen"), group("foundry"));
    assert.equal(group("weights"), group("foundry"));
    assert.equal(group("reels"), group("motion"));
    assert.equal(after.length, before.length);
    await sleep(820);
  },
};
