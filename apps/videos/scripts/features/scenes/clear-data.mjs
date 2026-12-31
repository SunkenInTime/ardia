import assert from "node:assert/strict";
import { CHROME_PRESETS, kitchen, music, engineering } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { commandScene, visit } from "./command-bar.mjs";

export default commandScene({
  spaces: [kitchen, music, engineering],
  chrome: CHROME_PRESETS.rightSidebar,
  tileCheck: "skip",
  poster: 2.75,
  clipAlt: "Clear Browsing Data opens over History to review the time range and data types. Escape closes it and leaves Market Notes in history.",
  async setup(ctx) {
    await visit(ctx, "coffee", "market");
  },
  async act({ key, active, call, move, sleep, width, height }) {
    await key("cmd-shift-backspace", 1100);
    assert.match((await active()).url, /^ardia:\/\/history\b/);
    await move(Math.round(width * 0.47), Math.round(height * 0.38), 730);
    await sleep(820);
    await move(Math.round(width * 0.46), Math.round(height * 0.62), 680);
    await sleep(570);
    await key("escape", 950);
    const { items } = await call("history.search", { profile: kitchen.id, query: "market" });
    assert.ok(items.some(row => row.url === url("market")));
  },
});
