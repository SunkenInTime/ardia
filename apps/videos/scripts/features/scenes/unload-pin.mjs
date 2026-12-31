import assert from "node:assert/strict";
import { CHROME_PRESETS, music, research, kitchen } from "../workspaces.mjs";

export default {
  spaces: [music, research, kitchen],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { showTabHoverMenu: false },
  tileCheck: "skip",
  poster: 2.6,
  clipAlt: "Set lists unloads, keeps its pinned row, then opens again in the same spot.",
  async setup({ call, sleep }) {
    await call("activate_tab", { tab: "sets" });
    await sleep(900);
    await call("activate_tab", { tab: "liner" });
  },
  async act({ call, move, click, sleep, sidebar }) {
    const pin = () => call("tabs.get", { tab: "sets" });
    assert.equal((await pin()).page, "loaded");
    await move(sidebar + 123, 350);
    await move(124, 118, 610);
    await sleep(400);
    await click(sidebar - 25, 118);
    await move(92, 147, 420);
    await sleep(850);
    const closed = await pin();
    assert.equal(closed.pinned, "row");
    assert.ok(["asleep", "idle"].includes(closed.page));
    await click(88, 118);
    await move(sidebar + 152, 280, 620);
    await sleep(980);
    assert.equal((await pin()).page, "loaded");
    assert.equal((await pin()).active, true);
  },
};
