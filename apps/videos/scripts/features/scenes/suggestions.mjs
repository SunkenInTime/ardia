import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, engineering, kitchen } from "../workspaces.mjs";
import { commandScene, visit } from "./command-bar.mjs";

export default commandScene({
  spaces: [editorial, engineering, kitchen],
  chrome: CHROME_PRESETS.compactBar,
  settings: { commandBarHistory: true, searchSuggestions: false },
  poster: 3.4,
  clipAlt: "Typing tea brings Tea House Guide back from browsing history with search predictions turned off.",
  async setup(ctx) {
    await visit(ctx, "teahouse");
  },
  async act({ key, type, sleep, call, active }) {
    const settings = await call("settings.get", { keys: ["commandBarHistory", "searchSuggestions"] });
    assert.equal(settings.commandBarHistory, true);
    assert.equal(settings.searchSuggestions, false);
    await key("cmd-l", 580);
    await type("tea", 195);
    await sleep(760);
    await type("house", 140);
    await sleep(1240);
    await key("escape", 710);
    assert.equal((await active()).id, "kyoto");
  },
});
