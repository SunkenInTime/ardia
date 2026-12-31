import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, kitchen, music } from "../workspaces.mjs";
import { commandScene } from "./command-bar.mjs";

export default commandScene({
  spaces: [travel, kitchen, music],
  chrome: CHROME_PRESETS.topToolbar,
  tileCheck: "skip",
  poster: 2.2,
  clipAlt: "The Madeira guide grows two steps, then shrinks one step before Reset returns the page to 100% and hides the magnifier.",
  async act({ key, active }) {
    assert.equal((await active()).zoom, 1);
    await key("cmd-=", 940);
    const larger = (await active()).zoom;
    assert.ok(larger > 1);
    await key("cmd-=", 1460);
    assert.ok((await active()).zoom > larger);
    await key("cmd--", 1060);
    assert.equal((await active()).zoom, larger);
    await key("cmd-0", 1200);
    assert.equal((await active()).zoom, 1);
  },
});
