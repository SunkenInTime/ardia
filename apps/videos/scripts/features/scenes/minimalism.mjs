import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, travel, music } from "../workspaces.mjs";

export default {
  spaces: [editorial, travel, music],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { minimalismMode: false, minimalismPinnedIcons: "letters" },
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 1.8,
  clipAlt: "Minimalism hides the toolbar above Kyoto Journal. Six Top Apps change from letters to site logos before the toolbar returns.",
  async act({ input, call, move, sleep, sidebar }) {
    const toggle = async expected => {
      await input({ type: "key", key: "ctrl-cmd-m" });
      await sleep(500);
      assert.equal((await call("settings.get", { keys: ["minimalismMode"] })).minimalismMode, expected);
    };
    await move(sidebar + 72, 242);
    await sleep(830);
    await toggle(true);
    await move(sidebar + 23, 103, 560);
    await sleep(620);
    const { values } = await call("settings.set", { values: { minimalismPinnedIcons: "logos" } });
    assert.equal(values.minimalismPinnedIcons, "logos");
    await sleep(1370);
    await toggle(false);
    await move(sidebar + 72, 242, 560);
    await sleep(380);
  },
};
