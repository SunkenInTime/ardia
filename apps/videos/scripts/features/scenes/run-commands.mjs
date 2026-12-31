import assert from "node:assert/strict";
import { CHROME_PRESETS, kitchen, music, studio } from "../workspaces.mjs";
import { commandScene, visit } from "./command-bar.mjs";

export default commandScene({
  spaces: [kitchen, music, studio],
  chrome: CHROME_PRESETS.topToolbar,
  poster: 2.65,
  clipAlt: "Typing History in the Command Bar opens a list of recently visited recipes and market notes.",
  async setup(ctx) {
    await visit(ctx, "market", "coffee", "recipes");
  },
  async act({ key, type, sleep, active }) {
    await key("cmd-l", 520);
    await type("history", 140);
    await sleep(1190);
    await key("enter", 1560);
    assert.match((await active()).url, /^ardia:\/\/history\/?$/);
  },
});
