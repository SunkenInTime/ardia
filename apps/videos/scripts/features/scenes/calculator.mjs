import assert from "node:assert/strict";
import { CHROME_PRESETS, kitchen, studio, music } from "../workspaces.mjs";
import { commandScene } from "./command-bar.mjs";

export default commandScene({
  spaces: [kitchen, studio, music],
  chrome: CHROME_PRESETS.borderless,
  poster: 3,
  clipAlt: "The Command Bar calculates 12 × 7 above Sourdough Timing and copies 84 without leaving the recipe.",
  async act({ key, type, sleep, active }) {
    await key("cmd-l", 540);
    await type("12*7", 205);
    await sleep(580);
    await key("down", 950);
    await key("enter", 1200);
    await key("escape", 630);
    assert.equal((await active()).id, "bread");
  },
});
