import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, product, kitchen } from "../workspaces.mjs";
import { indigoVelvet } from "../themes.mjs";
import { url } from "../seed.mjs";

export default {
  spaces: [{ ...editorial, tiles: editorial.tiles.slice(0, 3), pins: editorial.pins.slice(0, 2), theme: indigoVelvet }, product, kitchen],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { showTabHoverMenu: false },
  durationMin: 4,
  durationMax: 7,
  poster: 4.15,
  clipAlt: "The Tea House Guide stays attached to Kyoto Journal during a visit to Print Archive and reappears when the journal is selected.",
  async setup({ call, sleep }) {
    for (const tab of ["print", "kyoto"]) {
      await call("activate_tab", { tab });
      await sleep(650);
    }
    const { tab } = await call("peek.open", { tab: "kyoto", url: url("teahouse") });
    await sleep(1100);
    return { card: tab };
  },
  async act({ call, click, move, sleep, window, card, sidebar }) {
    const current = async () => (await call("windows.get", { window })).activeTab;
    await move(sidebar + 290, 310);
    await sleep(750);
    await click(102, 283);
    await sleep(1200);
    assert.equal(await current(), "print");
    await click(102, 246);
    await sleep(930);
    assert.equal(await current(), "kyoto");
    const [peek] = await call("peek.list");
    assert.equal(peek?.tab, card);
    assert.equal(peek.source, "kyoto");
    assert.equal(peek.url, url("teahouse"));
    await move(sidebar + 270, 340, 680);
    await sleep(710);
  },
};
