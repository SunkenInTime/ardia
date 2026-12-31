import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, music, research } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export function folderFiles(space, folder, items) {
  const { id } = folder;
  return {
    "live.json": {
      version: 2, accounts: {}, folderOrder: [id],
      folders: { [id]: { profileId: space.id, after: null, ...folder } },
      items: { [id]: items },
    },
  };
}

const id = "reading";
const articles = editorial.pages.slice(1).map(({ key, title }) => ({
  id: key, title, url: url(key), source: "notion", doc: { kind: "page" },
}));

export default {
  spaces: [{ ...editorial, tiles: editorial.tiles.slice(0, 3), pages: editorial.pages.slice(0, 1) }, music, research],
  chrome: CHROME_PRESETS.arcSidebar,
  extraFiles: folderFiles(editorial, { id, kind: "documents", name: "Editorial desk", sources: ["notion"], collapsed: true }, articles),
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 3.75,
  clipAlt: "An Editorial desk Live Folder expands in the sidebar and opens the Print Archive document.",
  async act({ call, window, sleep, move, sidebar, height }) {
    const folder = id;
    const { items } = await call("live.items", { folder });
    assert.equal(items.length, articles.length);
    await move(sidebar + 248, height - 208);
    await sleep(460);
    await move(105, 194, 660);
    assert.equal((await call("live.update", { folder, collapsed: false })).collapsed, false);
    await sleep(850);
    await move(98, 228, 490);
    const { tab } = await call("live.open", { folder, item: articles[0].id, window, background: true });
    await sleep(450);
    await call("activate_tab", { tab });
    await sleep(650);
    const opened = await call("tabs.get", { tab });
    assert.equal(opened.active, true);
    assert.equal(opened.url, articles[0].url);
    await move(sidebar + 248, 348, 680);
    await sleep(960);
  },
};
