import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, kitchen, studio } from "../workspaces.mjs";

export default {
  spaces: [engineering, kitchen, studio],
  chrome: CHROME_PRESETS.borderless,
  settings: { tabSwitcherOrder: "recent", tabSwitcherProfiles: "current", tabSwitcherView: "thumbnails" },
  durationMin: 4,
  durationMax: 7,
  poster: 2.35,
  clipAlt: "Control-Tab steps through Engineering previews, then switches from the Core API docs to System Architecture.",
  async setup({ call, sleep }) {
    for (const tab of ["schema", "systems", "release", "core"]) {
      await call("activate_tab", { tab });
      await sleep(720);
    }
  },
  async act({ call, input, window, move, width, height, sleep }) {
    const active = async () => (await call("windows.get", { window })).activeTab;
    await move(width - 161, height - 130);
    await sleep(720);
    await input({ type: "keydown", key: "ctrl-tab" });
    await sleep(980);
    await input({ type: "keydown", key: "ctrl-tab" });
    await sleep(1050);
    assert.equal(await active(), "core");
    await input({ type: "key", key: "enter" }, { type: "keyup", key: "ctrl-tab" });
    await sleep(1080);
    assert.equal(await active(), "systems");
    await move(width - 420, height - 320, 660);
    await sleep(560);
  },
};
