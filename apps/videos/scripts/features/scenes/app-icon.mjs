import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, kitchen, music } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";

export default settingsScene({
  spaces: [studio, kitchen, music],
  chrome: CHROME_PRESETS.softGlow,
  pane: "appearance",
  settings: { appIconTintWithTheme: false },
  poster: 4.3,
  clipAlt: "A search for App Icon reveals the designs in Appearance, and the Default preview takes on Studio’s tint.",
  async act({ call, search, move, height, sleep }) {
    await search("App Icon");
    await move(341, height - 111, 670);
    await sleep(360);
    const { values } = await call("settings.set", { values: { appIconTintWithTheme: true } });
    assert.equal(values.appIconTintWithTheme, true);
    await sleep(1300);
    await move(565, height - 97, 600);
    await sleep(350);
  },
});
