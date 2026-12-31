import assert from "node:assert/strict";
import { CHROME_PRESETS, research, music, product } from "../workspaces.mjs";

export default {
  spaces: [research, music, product],
  chrome: CHROME_PRESETS.arcSidebar,
  settings: { undoReopensClosedTab: true, showTabHoverMenu: false },
  tileCheck: "skip",
  minMotion: 0.18,
  poster: 2.35,
  clipAlt: "Fern Atlas moves into the pins and Undo restores the original sidebar order.",
  async act({ call, input, window, move, sleep, sidebar }) {
    const order = async () => (await call("tabs.list", { window, profile: research.id })).map(row => [row.id, row.pinned]);
    const before = await order();
    await move(sidebar + 148, 406);
    await sleep(430);
    await move(109, 315, 680);
    await input({ type: "key", key: "cmd-alt-shift-d" });
    await move(111, 260, 530);
    await sleep(1060);
    assert.equal((await call("tabs.get", { tab: "herbarium" })).pinned, "row");
    await input({ type: "focus_view" }, { type: "key", key: "cmd-z", native: true });
    await sleep(620);
    assert.deepEqual(await order(), before);
    await move(sidebar + 137, 371, 650);
    await sleep(940);
  },
};
