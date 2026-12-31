import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, product, music } from "../workspaces.mjs";

export default {
  spaces: [engineering, product, music],
  chrome: CHROME_PRESETS.topToolbar,
  poster: 2.5,
  async setup({ call, sleep }) {
    for (const tab of ["systems", "core"]) {
      await call("activate_tab", { tab });
      await sleep(650);
    }
  },
  async act({ call, sleep, move, drag, cut, sidebar, width, height }) {
    const rest = [sidebar + 124, Math.round(height * 0.6)];
    const divider = Math.round((width + sidebar - 9) / 2);
    const y = Math.round(height * 0.47);
    await move(...rest);
    await sleep(250);
    await move(sidebar / 2, 283, 460);
    await drag(sidebar + 116, y, 650, 390);
    await sleep(650);
    const [split] = await call("splits.list");
    assert.deepEqual(split?.tabs, ["systems", "core"]);
    await move(divider, y, 680);
    await drag(divider + 105, y, 650);
    await sleep(480);
    const [resized] = await call("splits.list");
    assert.ok(resized.panes[0].size > 0.55, JSON.stringify(resized));
    await move(divider + 235, y + 58, 560);
    await call("activate_tab", { tab: "core" });
    await sleep(660);
    await cut(async () => {
      await sleep(80);
      await call("splits.separate", { split: split.id });
      await sleep(300);
      assert.deepEqual(await call("splits.list"), []);
    });
    await move(...rest, 630);
    await sleep(220);
  },
};
