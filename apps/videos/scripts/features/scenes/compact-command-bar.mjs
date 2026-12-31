import assert from "node:assert/strict";
import { CHROME_PRESETS, music, studio, travel } from "../workspaces.mjs";
import { indigoVelvet } from "../themes.mjs";
import { commandScene } from "./command-bar.mjs";

export default commandScene({
  spaces: [{ ...music, theme: indigoVelvet }, studio, travel],
  chrome: CHROME_PRESETS.borderless,
  settings: { newTabOpens: "commandBar", newTabCommandBar: "compact", commandBarShowPinned: false },
  poster: 1.3,
  clipAlt: "A single search field appears over Liner Notes and grows to show Vinyl Index after the first keystrokes.",
  async act({ key, type, sleep, call, active }) {
    const settings = await call("settings.get", { keys: ["newTabCommandBar", "commandBarShowPinned"] });
    assert.equal(settings.newTabCommandBar, "compact");
    assert.equal(settings.commandBarShowPinned, false);
    await key("cmd-t", 1350);
    await type("vinyl", 165);
    await sleep(1380);
    await key("escape", 810);
    assert.equal((await active()).id, "liner");
  },
});
