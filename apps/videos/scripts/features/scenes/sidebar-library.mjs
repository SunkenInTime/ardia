import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, studio, music } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { swipe, warmProfiles } from "./profile-swipe.mjs";

const downloads = ["Madeira map.pdf", "Ferry tickets.pdf", "Coastal walks.gpx", "Packing list.txt"].map((filename, index) => ({
  id: "route-" + index, filename, path: "", url: url(travel.pages[index].key) + encodeURIComponent(filename),
  state: "finished", received: 820000 * (4 - index), total: 820000 * (4 - index), startTime: Date.now() - 60000 * (index + 1),
}));

export default {
  spaces: [travel, studio, music],
  chrome: CHROME_PRESETS.arcSidebar,
  tileCheck: "skip",
  extraFiles: {
    "config/config.json": { theme: "library" },
    "config/themes/library.json": { layout: { library: "swipe" } },
    "downloads.json": { version: 3, downloads },
  },
  durationMin: 4,
  durationMax: 7,
  poster: 2.1,
  clipAlt: "Swiping right from Travel reveals a map and tickets in Recent Downloads. Two left swipes return to Travel and continue to Studio.",
  async setup(ctx) {
    await warmProfiles(ctx, studio, travel);
  },
  async act(ctx) {
    const { call, move, sidebar, sleep, window } = ctx;
    await move(sidebar + 140, 351);
    await sleep(420);
    await move(sidebar / 2, 430, 570);
    await swipe(ctx, 1);
    await sleep(1370);
    const { items } = await call("downloads.list", { profile: travel.id });
    for (const file of downloads) assert.ok(items.some(d => d.filename === file.filename));
    for (const target of [travel, studio]) {
      await swipe(ctx, -1);
      await sleep(1090);
      assert.equal((await call("windows.get", { window })).profile, target.id);
    }
    await move(sidebar + 166, 331, 580);
    await sleep(330);
  },
};
