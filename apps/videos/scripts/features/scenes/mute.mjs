import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, travel, studio } from "../workspaces.mjs";
import { media, revealPlayer, startAudio } from "./mini-player.mjs";
import { waitForPage } from "./enter-destination.mjs";

export default {
  spaces: [{ ...editorial, pages: [editorial.pages[1], editorial.pages[0], ...editorial.pages.slice(2)] }, travel, studio],
  chrome: CHROME_PRESETS.borderless,
  durationMin: 4,
  durationMax: 7,
  poster: 3.8,
  clipAlt: "The speaker in Playing now mutes the Print Archive tab, then restores its sound without interrupting playback.",
  async setup(ctx) {
    await ctx.call("activate_tab", { tab: "kyoto" });
    await waitForPage(ctx, "kyoto");
    await ctx.call("activate_tab", { tab: "print" });
    await waitForPage(ctx, "print");
    return startAudio(ctx, "Print Archive", "Editorial Radio");
  },
  async act(ctx) {
    const { call, click, move, height, sidebar, sleep, source } = ctx;
    await revealPlayer(ctx, "kyoto");
    for (const muted of [true, false]) {
      await click(30, height - 69);
      await sleep(860);
      assert.equal((await call("tabs.get", { tab: source })).muted, muted);
      assert.equal((await media(call, source)).state, "playing");
    }
    await move(sidebar + 108, height - 212, 580);
    await sleep(460);
  },
};
