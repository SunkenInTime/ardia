import assert from "node:assert/strict";
import { CHROME_PRESETS, research, music, travel } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export async function openImport({ call, input, sleep }) {
  await input({ type: "key", key: "cmd-l" });
  await sleep(360);
  await input({ type: "text", text: "Import Browser Data" });
  await sleep(610);
  await input({ type: "key", key: "enter" });
  await sleep(1200);
  const { windows } = await call("debug.windows");
  assert.ok(windows.some(w => w.category === "import" && w.first_frame_drawn));
}

const bookmarks = travel.pages.map(({ key, title }) => ({ type: "url", name: title, url: url(key) }));

export default {
  spaces: [research, music],
  chrome: CHROME_PRESETS.compactBar,
  settings: { searchSuggestions: false },
  captureWindow: "import",
  tileCheck: "skip",
  extraFiles: {
    "home/Library/Application Support/Google/Chrome/Default/Bookmarks": {
      roots: { bookmark_bar: { type: "folder", name: "Field trip", children: bookmarks } },
    },
  },
  durationMin: 4,
  durationMax: 7,
  poster: 3.8,
  clipAlt: "Ardia finds Chrome and imports four travel bookmarks into Research.",
  setup: openImport,
  async act({ call, move, click, sleep }) {
    const imported = async () => {
      const { items } = await call("bookmarks.search", { profile: research.id });
      return bookmarks.filter(bookmark => items.some(item => item.url === bookmark.url));
    };
    assert.equal((await imported()).length, 0);
    await move(110, 176);
    await sleep(670);
    await move(289, 290, 530);
    await sleep(480);
    await click(570, 572);
    await move(432, 413, 590);
    await sleep(1880);
    assert.deepEqual(await imported(), bookmarks);
  },
};
