import assert from "node:assert/strict";
import { CHROME_PRESETS, music, travel, editorial } from "../workspaces.mjs";
import { warmProfiles } from "./profile-swipe.mjs";

export default {
  spaces: [music, travel, editorial],
  chrome: CHROME_PRESETS.arcSidebar,
  settings: { tabSwitcherOrder: "recent", tabSwitcherProfiles: "all", tabSwitcherView: "compactList" },
  tileCheck: "switch",
  durationMin: 4,
  durationMax: 7,
  poster: 2.1,
  clipAlt: "The compact switcher lists tabs from three Spaces and jumps from Liner Notes to Travel’s Madeira guide.",
  async setup(ctx) {
    await warmProfiles(ctx, editorial, travel, music);
  },
  async act({ call, input, window, move, sleep }) {
    const state = () => call("windows.get", { window });
    await move(1110, 640);
    await sleep(700);
    await input({ type: "keydown", key: "ctrl-tab" });
    await sleep(1720);
    assert.equal((await state()).profile, music.id);
    await input({ type: "key", key: "enter" }, { type: "keyup", key: "ctrl-tab" });
    await sleep(1110);
    const selected = await state();
    assert.equal(selected.profile, travel.id);
    assert.equal(selected.activeTab, "madeira");
    await move(690, 518, 750);
    await sleep(670);
  },
};
