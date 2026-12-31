import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, product, studio } from "../workspaces.mjs";
import { indigoVelvet } from "../themes.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";

export default settingsScene({
  spaces: [{ ...engineering, theme: indigoVelvet }, product, studio],
  chrome: CHROME_PRESETS.topToolbar,
  pane: "general",
  poster: 3.85,
  clipAlt: "Searching Settings for Command Line highlights the official plugin in the Plugins pane.",
  async act({ call, search, width, move, sleep }) {
    await search("command line");
    await move(width - 95, 130, 680);
    await sleep(1410);
    assert.equal((await call("settings.get", { keys: ["cliControl"] })).cliControl, true);
  },
});
