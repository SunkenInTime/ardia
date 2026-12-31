import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, product, travel } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { commandScene } from "./command-bar.mjs";

export default commandScene({
  spaces: [editorial, product, travel],
  chrome: CHROME_PRESETS.topToolbar,
  tileCheck: "skip",
  settings: { showFullUrl: true },
  poster: 1.45,
  clipAlt: "A toast confirms that Copy Clean Link removed the tracker. Pasting into the Command Bar shows the Kyoto Journal address without utm_source.",
  async setup({ page }) {
    const tracked = await page.eval('history.replaceState(null, "", "?utm_source=demo"); location.href');
    assert.equal(tracked, url("kyoto") + "?utm_source=demo");
    return { tracked };
  },
  async act({ key, active, tracked }) {
    assert.equal((await active()).url, tracked);
    await key("cmd-shift-c", 1880);
    await key("cmd-l", 670);
    await key("cmd-v", 1260);
    await key("enter", 1220);
    assert.equal((await active()).url, url("kyoto"));
  },
});
