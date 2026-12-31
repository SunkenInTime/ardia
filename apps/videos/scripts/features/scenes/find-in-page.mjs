import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, studio, product } from "../workspaces.mjs";
import { commandScene } from "./command-bar.mjs";

export default commandScene({
  spaces: [engineering, studio, product],
  chrome: CHROME_PRESETS.softGlow,
  minMotion: 1.0,
  poster: 2.7,
  clipAlt: "Find on Page highlights events in the API reference and moves forward and backward through the matches.",
  async setup({ page }) {
    const matches = await page.eval("document.body.innerText.match(/events/gi)?.length");
    assert.ok(matches >= 3);
  },
  async act({ key, type, sleep, active }) {
    await key("cmd-f", 560);
    await type("events", 130);
    await sleep(760);
    await key("enter", 710);
    await key("enter", 680);
    await key("shift-enter", 730);
    await key("escape", 680);
    assert.equal((await active()).id, "core");
  },
});
