import assert from "node:assert/strict";
import { CHROME_PRESETS, product, studio, research } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { linkSpace } from "./linked-profiles.mjs";
import { applyTabs } from "./top-apps.mjs";

export default {
  spaces: [{ ...product, tiles: product.tiles.slice(0, 3) }, research],
  chrome: CHROME_PRESETS.arcSidebar,
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 2.5,
  clipAlt: "Launch Notes stays in the same spot among the Top Apps as the project tabs change from Product to Studio and back.",
  async setup(ctx) {
    const linked = await linkSpace(ctx, product, studio, true);
    await applyTabs(ctx.call, { op: "tab.pin", tabs: ["launch"], as: "tile" });
    return { linked };
  },
  async act({ call, window, move, sleep, click, linked, sidebar, height }) {
    const tiles = async profile => (await call("tabs.list", { window, profile })).filter(t => t.pinned === "tile").map(t => t.pinnedUrl);
    const shared = await tiles(product.id);
    assert.ok(shared.includes(url("launch")));
    await move(sidebar + 180, 335);
    await sleep(460);
    await move(sidebar / 2, height - 89, 630);
    for (const [offset, profile] of [[12, linked], [-12, product.id]]) {
      await click(sidebar / 2 + offset, height - 22);
      await move(sidebar / 2, height - 114, 350);
      await sleep(1010);
      assert.equal((await call("windows.get", { window })).profile, profile);
      assert.deepEqual(await tiles(profile), shared);
    }
    await move(sidebar + 124, 342, 670);
    await sleep(420);
  },
};
