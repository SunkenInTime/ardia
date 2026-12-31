import assert from "node:assert/strict";
import { CHROME_PRESETS, kitchen, studio, product } from "../workspaces.mjs";
import { mossOchre } from "../themes.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";

export default settingsScene({
  spaces: [{ ...kitchen, theme: mossOchre }, studio, product],
  chrome: CHROME_PRESETS.arcSidebar,
  settings: { showCliPill: true },
  pane: "general",
  poster: 4.65,
  clipAlt: "Searching Settings for “control pill” leads to the Command Line controls.",
  async act({ call, search, click, move, width, sleep }) {
    await search("control pill");
    await click(Math.round(width * 0.52), 130);
    await sleep(620);
    await move(width - 105, 285, 540);
    await sleep(740);
    const settings = await call("settings.get", { keys: ["cliControl", "showCliPill"] });
    assert.equal(settings.cliControl, true);
    assert.equal(settings.showCliPill, true);
  },
});
