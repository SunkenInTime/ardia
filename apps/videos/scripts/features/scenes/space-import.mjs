import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, research, studio, travel } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { openImport } from "./browser-import.mjs";

const sources = [studio, research];
const spaces = sources.map(({ id, name }) => ({
  id, title: name, profile: { default: true }, containerIDs: ["pinned", id + "-pins"],
}));
const items = sources.flatMap(({ id, pages }) => [
  { id: id + "-pins", childrenIds: pages.map(site => site.key), data: { itemContainer: { containerType: { spaceItems: { _0: id } } } } },
  ...pages.map(({ key, title }) => ({ id: key, parentID: id + "-pins", data: { tab: { savedURL: url(key), savedTitle: title } } })),
]);

export default {
  spaces: [editorial, travel],
  chrome: CHROME_PRESETS.rightSidebar,
  settings: { searchSuggestions: false },
  captureWindow: "import",
  tileCheck: "skip",
  extraFiles: {
    "home/Library/Application Support/Arc/StorableSidebar.json": { sidebar: { containers: [{ global: {} }, { spaces, items }] } },
    "home/Library/Application Support/Arc/User Data/Local State": { profile: { last_used: "Default" } },
  },
  durationMin: 4,
  durationMax: 7,
  poster: 2.7,
  clipAlt: "The Space importer lists Studio and Research together and brings over the pinned tabs from both Spaces.",
  setup: openImport,
  async act({ call, move, click, sleep }) {
    const pins = async () => (await call("windows")).flatMap(w => w.tabs).filter(tab => tab.pinned);
    const expected = sources.map(space => url(space.pages[0].key));
    assert.ok((await pins()).every(tab => !expected.includes(tab.url)));
    await move(201, 195);
    await sleep(680);
    await click(570, 572);
    await sleep(520);
    await move(288, 211, 640);
    await sleep(870);
    await click(570, 572);
    await move(483, 434, 440);
    await sleep(1700);
    const imported = await pins();
    for (const address of expected) assert.ok(imported.some(tab => tab.url === address), address);
  },
};
