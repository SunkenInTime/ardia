import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, editorial, music } from "../workspaces.mjs";
import { commandScene } from "./command-bar.mjs";

export default commandScene({
  spaces: [studio, editorial, music],
  chrome: CHROME_PRESETS.compactBar,
  settings: { commandBarPlacement: "centredOnClick" },
  poster: 2.8,
  clipAlt: "The address opens over the center of Form Studio and offers Motion Archive as you type.",
  async act({ key, type, sleep, active, call }) {
    const settings = await call("settings.get", { keys: ["commandBarPlacement"] });
    assert.equal(settings.commandBarPlacement, "centredOnClick");
    await key("cmd-l", 900);
    await type("motion", 154);
    await sleep(1550);
    await key("escape", 850);
    assert.equal((await active()).id, "form");
  },
});
