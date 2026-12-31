import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, research, engineering } from "../workspaces.mjs";
import { media, startAudio } from "./mini-player.mjs";

export default {
  spaces: [studio, research, engineering],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { playingNowAcrossProfiles: true },
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 3.25,
  clipAlt: "The Playing now card stays in place as Studio switches to Research. The listener pauses the Studio recording from the fern atlas.",
  async setup(ctx) {
    const { call, window, sleep } = ctx;
    for (const profile of [research.id, studio.id]) {
      await call("windows.switchProfile", { window, profile });
      await sleep(900);
    }
    return startAudio(ctx, "Form in motion", "Studio Sessions");
  },
  async act({ call, window, source, move, click, sidebar, height, sleep }) {
    const x = sidebar / 2;
    await move(x + 150, height - 205);
    await sleep(450);
    await click(x, height - 22);
    await sleep(960);
    assert.equal((await call("windows.get", { window })).profile, research.id);
    assert.equal((await media(call, source)).state, "playing");
    await move(x, height - 69, 480);
    await sleep(720);
    await click(x, height - 69);
    await sleep(850);
    assert.equal((await media(call, source)).state, "paused");
    assert.equal((await call("windows.get", { window })).activeTab, "herbarium");
    await move(x + 150, height - 205, 570);
    await sleep(480);
  },
};
