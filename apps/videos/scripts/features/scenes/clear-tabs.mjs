import assert from "node:assert/strict";
import { CHROME_PRESETS, product, kitchen, editorial } from "../workspaces.mjs";

export default {
  spaces: [{ ...product, tiles: product.tiles.slice(0, 3) }, kitchen, editorial],
  chrome: CHROME_PRESETS.compactBar,
  settings: { showClearButton: true },
  tileCheck: "skip",
  minMotion: 0.25,
  poster: 3.4,
  clipAlt: "Clear removes the Product tabs below the divider and leaves Feedback inbox and Team goals in place.",
  async setup({ call, sleep }) {
    await call("activate_tab", { tab: "feedback" });
    await sleep(850);
  },
  async act({ call, window, move, sleep, input, sidebar }) {
    const rows = () => call("tabs.list", { window, profile: product.id });
    const before = await rows();
    assert.equal(before.filter(tab => !tab.pinned).length, product.pages.length);
    await move(sidebar + 180, 369);
    await sleep(520);
    await move(95, 184, 720);
    await sleep(480);
    assert.equal(before.find(tab => tab.active)?.id, "feedback");
    await input({ type: "key", key: "cmd-shift-k" });
    await sleep(1070);
    const after = await rows();
    assert.equal(after.find(tab => tab.active)?.id, "feedback");
    assert.deepEqual(after.map(tab => tab.id).sort(), before.filter(tab => tab.pinned).map(tab => tab.id).sort());
    await move(sidebar + 126, 340, 660);
    await sleep(910);
  },
};
