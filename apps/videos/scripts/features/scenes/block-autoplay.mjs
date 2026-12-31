import assert from "node:assert/strict";
import { CHROME_PRESETS, product, research, music } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";
import { updateSetting } from "./memory-saver.mjs";
import { showDetail } from "./filter-lists.mjs";

export default settingsScene({
  spaces: [product, research, music],
  chrome: CHROME_PRESETS.topToolbar,
  pane: "profiles",
  settings: { blockAutoplayEverywhere: false },
  poster: 3.65,
  clipAlt: "Site settings opens for Product and Block autoplay on every site turns on under All sites.",
  async act({ call, move, sleep, width }) {
    await move(432, 326, 670);
    await sleep(290);
    await showDetail(call, "sites");
    await sleep(730);
    assert.equal((await call("settings.get", { keys: ["blockAutoplayEverywhere"] })).blockAutoplayEverywhere, false);
    await move(width - 72, 145, 760);
    await sleep(240);
    await updateSetting(call, { blockAutoplayEverywhere: true });
    await sleep(1510);
  },
});
