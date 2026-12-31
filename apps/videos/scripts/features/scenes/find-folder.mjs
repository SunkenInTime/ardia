import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, research, editorial } from "../workspaces.mjs";
import { commandScene } from "./command-bar.mjs";

export default commandScene({
  spaces: [engineering, research, editorial],
  chrome: CHROME_PRESETS.borderless,
  poster: 3.15,
  clipAlt: "The Command Bar finds Infrastructure, expands its folder and selects a tab inside it.",
  async act({ key, type, sleep, active }) {
    await key("cmd-l", 480);
    await type("infrastructure", 109);
    await key("down", 1280);
    await key("enter", 1360);
    assert.equal((await active()).group, "engineering-folder");
  },
});
