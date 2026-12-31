import assert from "node:assert/strict";
import { CHROME_PRESETS, product, travel, music } from "../workspaces.mjs";

export default {
  spaces: [product, travel, music],
  chrome: CHROME_PRESETS.compactBar,
  settings: { mouseButtonsSwitchProfiles: false },
  captureWindow: "settings",
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 3.7,
  clipAlt: "Profiles settings scroll to the switch that lets the mouse’s Back and Forward buttons change Spaces over the sidebar.",
  async setup({ call }) {
    await call("open_url", { url: "ardia://settings/profiles" });
  },
  async act({ call, move, sleep, input, width, height }) {
    const enabled = async () => (await call("settings.get", { keys: ["mouseButtonsSwitchProfiles"] })).mouseButtonsSwitchProfiles;
    assert.equal(await enabled(), false);
    const x = Math.round(width * 0.67);
    const y = Math.round(height * 0.64);
    await move(x, y);
    await sleep(520);
    for (let i = 0; i < 12; i++) {
      await input({ type: "scroll", phase: i ? "changed" : "began", x, y, dy: -200 });
      await sleep(55);
    }
    await input({ type: "scroll", phase: "ended", x, y, dy: 0 });
    await sleep(680);
    await move(width - 64, height - 174, 740);
    await sleep(370);
    await call("settings.set", { values: { mouseButtonsSwitchProfiles: true } });
    await sleep(960);
    assert.equal(await enabled(), true);
    await move(x, y, 550);
    await sleep(400);
  },
};
