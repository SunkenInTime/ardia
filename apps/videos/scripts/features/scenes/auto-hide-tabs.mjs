import assert from "node:assert/strict";
import { CHROME_PRESETS, kitchen, travel, studio } from "../workspaces.mjs";

export default {
  spaces: [kitchen, travel, studio],
  chrome: CHROME_PRESETS.rightSidebar,
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 2.75,
  clipAlt: "The Kitchen sidebar slides off the right edge, floats back over the recipe on hover and docks again.",
  async act({ call, window, move, sleep, input, width, sidebar }) {
    const shown = async () => (await call("windows.get", { window })).tabsShown;
    const toggle = () => input({ type: "key", key: "cmd-s" });
    await move(width - sidebar - 160, 460);
    await sleep(570);
    await toggle();
    await sleep(780);
    assert.equal(await shown(), false);
    await move(width - 1, 430, 760);
    await sleep(430);
    await move(width - sidebar / 2, 398, 350);
    await sleep(650);
    await move(width - sidebar - 160, 460, 610);
    await sleep(650);
    await toggle();
    await sleep(850);
    assert.equal(await shown(), true);
  },
};
