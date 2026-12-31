import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, music, kitchen } from "../workspaces.mjs";
import { media, revealPlayer, startAudio } from "./mini-player.mjs";
import { waitForPage } from "./enter-destination.mjs";

export default {
  spaces: [{ ...travel, pages: [travel.pages[1], travel.pages[0], ...travel.pages.slice(2)] }, music, kitchen],
  chrome: CHROME_PRESETS.softGlow,
  durationMin: 4,
  durationMax: 7,
  poster: 4.6,
  clipAlt: "The sidebar speaker expands into a slider. Dragging it left lowers the volume while the Madeira guide stays open.",
  async setup(ctx) {
    await ctx.call("activate_tab", { tab: "madeira" });
    await waitForPage(ctx, "madeira");
    await ctx.call("activate_tab", { tab: "trails" });
    await waitForPage(ctx, "trails");
    return startAudio(ctx, "Coastal walks", "Waypoint Audio");
  },
  async act(ctx) {
    const { move, drag, sleep, sidebar, height, call, source } = ctx;
    await revealPlayer(ctx, "madeira");
    const y = height - 69;
    await move(30, y, 440);
    await sleep(500);
    const before = await media(call, source);
    assert.ok(before.volume > 0.7);
    await move(sidebar - 54, y, 510);
    await drag(90, y, 720);
    await sleep(520);
    const after = await media(call, source);
    assert.ok(after.volume > 0 && after.volume < before.volume - 0.25);
    assert.equal(after.state, "playing");
    await move(sidebar + 120, y - 140, 580);
    await sleep(480);
  },
};
