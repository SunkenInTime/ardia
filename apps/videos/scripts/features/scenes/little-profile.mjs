import assert from "node:assert/strict";
import { CHROME_PRESETS, product, studio, travel } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { littleScene } from "./little-ardia.mjs";

export default littleScene({
  spaces: [product, studio, travel],
  chrome: CHROME_PRESETS.softGlow,
  page: "form",
  minMotion: 0.15,
  poster: 3.25,
  clipAlt: "The profile shortcut switches Form Studio from Product to Studio in the same Little Ardia window.",
  async act({ call, input, move, sleep, width, height, window, tab }) {
    assert.equal((await call("windows.get", { window })).profile, product.id);
    await move(width - 220, Math.round(height * 0.46));
    await sleep(530);
    await move(width - 26, 19, 740);
    await sleep(850);
    await input({ type: "key", key: "alt-cmd-right" });
    await sleep(1050);
    const changed = await call("windows.get", { window });
    assert.equal(changed.kind, "little");
    assert.equal(changed.profile, studio.id);
    assert.notEqual(changed.activeTab, tab);
    assert.equal((await call("tabs.get", { tab: changed.activeTab })).url, url("form"));
    await move(width - 186, 175, 650);
    await sleep(1100);
  },
});
