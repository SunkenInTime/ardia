import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { CHROME_PRESETS, editorial, research, travel } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";
import { scrollSettings, showDetail } from "./filter-lists.mjs";

export default settingsScene({
  spaces: [editorial, research, travel],
  chrome: CHROME_PRESETS.rightSidebar,
  pane: "privacy",
  poster: 3.1,
  clipAlt: "What’s sent opens from Privacy and scrolls through the diagnostic categories with sharing off.",
  async setup({ instance }) {
    return { telemetry: join(instance.data, "telemetry.json") };
  },
  async act({ call, move, input, sleep, width, height, telemetry }) {
    const sharing = () => JSON.parse(readFileSync(telemetry, "utf8")).sharing;
    assert.equal(sharing(), false);
    const x = Math.round(width * 0.6);
    await move(x, height - 126, 760);
    await sleep(370);
    await showDetail(call, "crashdetails");
    await sleep(960);
    await move(x + 110, 267, 550);
    await scrollSettings(input, sleep, x, 295, [-32, -62, -87, -81, -65, -35, 0]);
    await sleep(1440);
    assert.equal(sharing(), false);
  },
});
