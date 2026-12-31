import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, studio, music, research, product, engineering, editorial, kitchen } from "../workspaces.mjs";

const pages = [travel, studio, music, research, product, engineering, editorial].flatMap(space => space.pages);

export default {
  spaces: [{ ...travel, tiles: travel.tiles.slice(0, 3), pages }, kitchen],
  chrome: CHROME_PRESETS.arcSidebar,
  settings: { showTabHoverMenu: false },
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 2.2,
  clipAlt: "After Madeira scrolls out of sight, its arrow brings the selected tab back just above Coastal Walks.",
  async setup({ call, sleep }) {
    await call("activate_tab", { tab: "trails" });
    await sleep(650);
    await call("activate_tab", { tab: "madeira" });
    await sleep(450);
  },
  async act({ call, move, sleep, input, click, sidebar, window }) {
    const x = sidebar / 2;
    const scroll = (phase, dy) => input({ type: "scroll", native: true, x, y: 430, phase, dy });
    const active = async () => (await call("windows.get", { window })).activeTab;
    assert.equal(await active(), "madeira");
    await move(sidebar + 142, 482);
    await sleep(370);
    await move(x, 430, 500);
    await scroll("began", -8);
    for (const dy of [-17, -33, -49, -61, -70, -76, -68, -55, -42, -28, -14]) {
      await scroll("changed", dy);
      await sleep(35);
    }
    await scroll("ended", 0);
    await sleep(760);
    const listTop = 86 + 41 + 6;
    await click(x, listTop + 6 + 14);
    await sleep(880);
    assert.equal(await active(), "madeira");
    await click(x, listTop + 6 + 17 + 37);
    await move(sidebar + 160, 340, 610);
    await sleep(900);
    assert.equal(await active(), "trails");
  },
};
