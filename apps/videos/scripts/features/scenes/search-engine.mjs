import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, studio, engineering } from "../workspaces.mjs";
import { commandScene } from "./command-bar.mjs";

export default commandScene({
  spaces: [travel, studio, engineering],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { searchEngine: "duckduckgo" },
  poster: 3.15,
  clipAlt: "DuckDuckGo appears as the default destination for a search about Madeira ferry times.",
  async act({ call, key, type, sleep, active }) {
    const engines = await call("search.engines", {});
    assert.equal(engines.find(engine => engine.default)?.id, "duckduckgo");
    await key("cmd-l", 510);
    await type("madeira ferry times", 94);
    await sleep(1430);
    await key("escape", 720);
    assert.equal((await active()).id, "madeira");
  },
});
