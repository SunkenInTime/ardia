import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, music, product } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export default {
  spaces: [studio, music, product],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { showTabHoverMenu: false },
  tileCheck: "skip",
  minMotion: 0.18,
  poster: 2.1,
  clipAlt: "Form Studio moves above the divider as a pin, then returns to the regular tab list.",
  async act({ call, window, input, move, sleep, sidebar }) {
    const row = () => call("tabs.get", { tab: "form" });
    assert.equal((await row()).pinned, null);
    await move(sidebar + 170, 394);
    await move(107, 248, 650);
    await sleep(430);
    await input({ type: "key", key: "cmd-alt-shift-d" });
    await move(102, 192, 510);
    await sleep(1050);
    assert.equal((await row()).pinned, "row");
    assert.equal((await row()).pinnedUrl, url("form"));
    await input({ type: "key", key: "cmd-alt-shift-d" });
    await move(sidebar + 134, 340, 650);
    await sleep(1120);
    assert.equal((await row()).pinned, null);
    assert.equal((await call("windows.get", { window })).activeTab, "form");
  },
};
