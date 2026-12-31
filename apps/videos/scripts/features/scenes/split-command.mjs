import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, editorial, music } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export default {
  spaces: [{ ...studio, pages: studio.pages.filter(site => site.key !== "foundry") }, editorial, music],
  chrome: CHROME_PRESETS.compactBar,
  durationMin: 4,
  durationMax: 7,
  poster: 4.2,
  clipAlt: "The Command Bar opens Type Foundry beside a Form Studio project with Option-Return.",
  async act({ call, input, move, sleep, width, height }) {
    await move(width - 285, height - 235);
    await sleep(530);
    await input({ type: "key", key: "cmd-l" });
    await sleep(470);
    for (const text of ["http://", "found", "ry", ".example", "/"]) {
      await input({ type: "text", text });
      await sleep(190);
    }
    await sleep(540);
    await input({ type: "key", key: "alt-enter" });
    await sleep(1100);
    const [split] = await call("splits.list");
    assert.equal(split?.tabs[0], "form");
    assert.equal((await call("tabs.get", { tab: split.tabs[1] })).url, url("foundry"));
    await move(width - 263, 265, 680);
    await sleep(1050);
  },
};
