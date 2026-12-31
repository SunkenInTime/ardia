import assert from "node:assert/strict";
import { CHROME_PRESETS, music, product, studio } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { commandScene } from "./command-bar.mjs";

export default commandScene({
  spaces: [music, product, studio],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { bookmarksBar: "never", bookmarksImportDismissed: true },
  poster: 3.1,
  clipAlt: "The bookmarks bar appears with saved music links, then Liner Notes is bookmarked alongside them.",
  async setup({ call }) {
    for (const { key, title } of [...music.pins, ...music.pages.slice(1)]) {
      await call("bookmarks.add", { profile: music.id, title, url: url(key) });
    }
  },
  async act({ key, call, active }) {
    await key("cmd-shift-b", 1470);
    assert.equal((await call("settings.get", { keys: ["bookmarksBar"] })).bookmarksBar, "always");
    await key("cmd-d", 1650);
    await key("enter", 1150);
    const { items } = await call("bookmarks.search", { profile: music.id, query: "Liner Notes" });
    assert.ok(items.some(item => item.url === url("liner")));
    assert.equal((await active()).id, "liner");
  },
});
