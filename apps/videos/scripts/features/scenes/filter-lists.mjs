import assert from "node:assert/strict";
import { CHROME_PRESETS, music, engineering, kitchen } from "../workspaces.mjs";
import { indigoVelvet } from "../themes.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";

export async function showDetail(call, pane) {
  const result = await call("open_url", { url: "ardia://settings/" + pane });
  assert.equal(result.opened, true);
}

export async function scrollSettings(input, sleep, x, y, deltas) {
  for (const [i, dy] of deltas.entries()) {
    const phase = i === 0 ? "began" : i === deltas.length - 1 ? "ended" : "changed";
    const receipt = await input({ type: "scroll", x, y, dx: 0, dy, phase });
    assert.equal(receipt.window, "settings");
    assert.ok(receipt.queued > 0);
    await sleep(80);
  }
}

export default settingsScene({
  spaces: [{ ...music, theme: indigoVelvet }, engineering, kitchen],
  chrome: CHROME_PRESETS.compactBar,
  pane: "general",
  poster: 4.4,
  clipAlt: "Filters and exceptions opens from General settings and scrolls from custom lists to the built-in filters.",
  async act({ call, search, input, sleep }) {
    assert.equal((await call("sites.adBlocker")).enabled, true);
    await search("filter lists");
    await showDetail(call, "filterlists");
    await sleep(860);
    await scrollSettings(input, sleep, 536, 395, [-70, -98, -120, -90, -60, 0]);
    await sleep(1130);
  },
});
