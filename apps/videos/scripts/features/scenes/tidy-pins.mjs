import assert from "node:assert/strict";
import { CHROME_PRESETS, kitchen, studio, research } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { favicon } from "../icons.mjs";

function recipe(id, title) {
  const address = url(id + ".recipes");
  return { id: "recipe-" + id, title, profileId: kitchen.id, url: address, favicon: favicon("book"), pinned: true, pinnedAsRow: true, pinnedUrl: address };
}

export default {
  spaces: [kitchen, studio, research],
  chrome: CHROME_PRESETS.softGlow,
  settings: { showTabHoverMenu: false },
  extraTabs: [recipe("bread", "Sourdough Timing"), recipe("coffee", "Coffee Roasters")],
  tileCheck: "skip",
  minMotion: 1.0,
  poster: 3.9,
  clipAlt: "Tidy Pins gathers three recipe pins into a single folder in the Kitchen sidebar.",
  async act({ call, window, input, move, sleep, sidebar }) {
    const pins = async () => (await call("workspace", { window, profile: kitchen.id })).windows[0].spaces[0].pinned;
    const ids = ["recipe-bread", "recipe-coffee", "recipes"];
    const before = await pins();
    assert.ok(ids.every(id => before.some(row => row.id === id)));
    await move(sidebar + 185, 425);
    await sleep(560);
    await input({ type: "key", key: "cmd-l" });
    await sleep(360);
    for (const text of "Tidy Pins") {
      await input({ type: "text", text });
      await sleep(90);
    }
    await sleep(820);
    await input({ type: "key", key: "enter" });
    await move(115, 151, 690);
    await sleep(870);
    const folder = (await pins()).find(row => row.type === "group");
    assert.equal(folder.pinned, true);
    assert.deepEqual(folder.items.map(row => row.id).sort(), ids);
    await move(sidebar + 121, 328, 580);
    await sleep(610);
  },
};
