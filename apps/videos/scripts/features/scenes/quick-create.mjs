import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, product, music } from "../workspaces.mjs";
import { commandScene } from "./command-bar.mjs";

export default commandScene({
  spaces: [editorial, product, music],
  chrome: CHROME_PRESETS.softGlow,
  poster: 3.1,
  clipAlt: "A search for New doc finds a saved docs.new shortcut over Kyoto Journal.",
  async setup({ call }) {
    const bookmark = await call("bookmarks.add", { profile: editorial.id, title: "New doc", url: "https://docs.new/" });
    assert.equal(bookmark.title, "New doc");
  },
  async act({ key, type, sleep, call, active }) {
    await key("cmd-l", 560);
    await type("new doc", 150);
    await sleep(1780);
    const { items } = await call("bookmarks.search", { profile: editorial.id, query: "New doc" });
    assert.ok(items.some(item => item.url === "https://docs.new/"));
    await key("escape", 850);
    assert.equal((await active()).id, "kyoto");
  },
});
