import assert from "node:assert/strict";
import { CHROME_PRESETS, kitchen, research, travel } from "../workspaces.mjs";

export default {
  spaces: [kitchen, research, travel],
  chrome: CHROME_PRESETS.softGlow,
  durationMin: 4,
  durationMax: 7,
  poster: 2.6,
  clipAlt: "The sourdough schedule moves to the right of the pantry index, then returns to the left.",
  async setup({ call, sleep }) {
    const split = await call("splits.create", { tabs: ["bread", "pantry"] });
    assert.deepEqual(split.tabs, ["bread", "pantry"]);
    await sleep(1000);
  },
  async act({ input, call, move, sleep, sidebar, width }) {
    await move(sidebar + 235, 354);
    await sleep(850);
    await input({ type: "key", key: "ctrl-alt-right" });
    await sleep(1000);
    assert.deepEqual((await call("splits.list"))[0].tabs, ["pantry", "bread"]);
    await move(width - 265, 440, 800);
    await sleep(470);
    await input({ type: "key", key: "ctrl-alt-left" });
    await sleep(1500);
    assert.deepEqual((await call("splits.list"))[0].tabs, ["bread", "pantry"]);
  },
};
