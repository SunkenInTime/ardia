import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, kitchen, engineering } from "../workspaces.mjs";
import { mossOchre } from "../themes.mjs";

export default {
  spaces: [{ ...travel, theme: mossOchre }, kitchen, engineering],
  chrome: CHROME_PRESETS.topToolbar,
  durationMin: 4,
  durationMax: 7,
  poster: 2.4,
  clipAlt: "The Madeira guide grows wider as the divider moves right. A double-click restores equal widths for the guide and trail map.",
  async setup({ call, sleep }) {
    const split = await call("splits.create", { tabs: ["madeira", "trails"] });
    assert.deepEqual(split.panes.map(pane => pane.size), [0.5, 0.5]);
    await sleep(950);
  },
  async act({ call, input, move, drag, sleep, sidebar, width, height }) {
    const x = Math.round((width + sidebar - this.chrome.pageFrame) / 2);
    const y = Math.round(height * 0.47);
    await move(x - 212, y + 90);
    await sleep(450);
    await move(x, y, 590);
    await drag(x + 148, y, 800, 250);
    await sleep(740);
    const [wide] = await call("splits.list");
    assert.ok(wide.panes[0].size > 0.6);
    await input({ type: "click", x: x + 148, y, clicks: 2, native: true });
    await sleep(730);
    const [even] = await call("splits.list");
    assert.deepEqual(even.panes.map(pane => pane.size), [0.5, 0.5]);
    await move(x + 282, y + 84, 610);
    await sleep(900);
  },
};
