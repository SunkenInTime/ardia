import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, travel, studio } from "../workspaces.mjs";
import { finishedFile, prepareDownload } from "./downloads.mjs";

export default {
  spaces: [{ ...engineering, pages: [engineering.pages[2], ...engineering.pages.filter(site => site.key !== "release")] }, travel, studio],
  chrome: CHROME_PRESETS.softGlow,
  tileCheck: "skip",
  minMotion: 0.05,
  durationMin: 4,
  durationMax: 7,
  poster: 3.25,
  clipAlt: "Dragging the Downloads circle lifts the latest release checklist as a file icon and carries it across the sidebar.",
  async setup(ctx) {
    const { call, sleep, input } = ctx;
    const { link, file } = await prepareDownload(ctx, "Release Checklist.txt");
    assert.equal((await call("tabs.click", link)).clicked, true);
    await sleep(1400);
    const { id } = await finishedFile(call, file);
    await input({ type: "key", key: "escape" });
    return { file, id };
  },
  async act({ move, sleep, height, sidebar, call, file, id }) {
    await move(sidebar + 160, height - 246);
    await sleep(480);
    await move(22, height - 22, 840);
    await sleep(530);
    await move(22, height - 22, 0, "down");
    await sleep(150);
    await move(sidebar - 52, height - 220, 1010, "drag");
    await sleep(720);
    await move(70, height - 100, 830, "drag");
    await move(70, height - 100, 0, "up");
    await sleep(650);
    assert.equal((await finishedFile(call, file)).id, id);
  },
};
