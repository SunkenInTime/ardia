import assert from "node:assert/strict";
import { apricotMist } from "../themes.mjs";
import { CHROME_PRESETS, travel, kitchen, editorial } from "../workspaces.mjs";

export default {
  spaces: [travel, kitchen, editorial],
  chrome: CHROME_PRESETS.arcSidebar,
  settings: { spacesFollowAppearance: true },
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 2.4,
  clipAlt: "The Travel window turns apricot in light mode and returns to dark plum around the same Madeira guide.",
  async act({ call, sleep, move, sidebar }) {
    await move(sidebar + 80, 225);
    await sleep(820);
    for (const theme of [apricotMist, travel.theme]) {
      const profile = await call("profiles.setLook", { profile: travel.id, theme });
      assert.equal(profile.theme.mode, theme.mode);
      const { values } = await call("settings.set", { values: { appearance: theme.mode } });
      assert.equal(values.appearance, theme.mode);
      await move(sidebar + 80, theme === apricotMist ? 390 : 225, 660);
      await sleep(1430);
    }
  },
};
