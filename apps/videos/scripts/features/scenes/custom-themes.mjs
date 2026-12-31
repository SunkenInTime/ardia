import assert from "node:assert/strict";
import { writeFile } from "node:fs/promises";
import { join } from "node:path";
import { CHROME_PRESETS, research, editorial, product } from "../workspaces.mjs";

const field = { metrics: { sidebarWidth: 236, rowHeight: 30, rowGap: 2 } };
const atlas = {
  type: { family: "Avenir Next", scale: 1.1 },
  metrics: { sidebarWidth: 308, rowHeight: 39, rowGap: 5, radius: { row: 11 } },
  layout: { newTab: "bottom" },
};

export default {
  spaces: [research, editorial, product],
  chrome: CHROME_PRESETS.rightSidebar,
  tileCheck: "skip",
  extraFiles: {
    "config/config.json": { theme: "field" },
    "config/themes/field.json": field,
    "config/themes/atlas.json": atlas,
  },
  durationMin: 4,
  durationMax: 7,
  poster: 2.6,
  clipAlt: "Switching JSON themes widens the right sidebar, spaces out the research tabs and moves New Tab below them.",
  async setup({ instance }) {
    return { config: join(instance.data, "config", "config.json") };
  },
  async act({ call, move, sleep, config, width, height }) {
    await move(width - 373, height - 180);
    await sleep(840);
    for (const [theme, expected] of [["atlas", atlas], ["field", field]]) {
      await writeFile(config, JSON.stringify({ theme }));
      await move(width - 373, theme === "atlas" ? 260 : height - 180, 890);
      await sleep(740);
      const { sidebarWidth } = await call("settings.get", { keys: ["sidebarWidth"] });
      assert.equal(sidebarWidth, expected.metrics.sidebarWidth);
      await sleep(530);
    }
  },
};
