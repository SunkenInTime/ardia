import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, product, travel } from "../workspaces.mjs";

export default {
  spaces: [engineering, product, travel],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { swipeBetweenTabs: true },
  poster: 2.15,
  clipAlt: "A two-finger swipe over the toolbar switches from Core API Docs to System Architecture and back.",
  async setup({ call, sleep }) {
    for (const tab of ["systems", "core"]) {
      await call("activate_tab", { tab });
      await sleep(720);
    }
  },
  async act({ call, window, move, input, sleep, width }) {
    const x = width / 2;
    const y = 29;
    const swipe = async direction => {
      for (const [phase, distance] of [["began", 3], ["changed", 8], ["changed", 15], ["changed", 6], ["ended", 0]]) {
        await input({ type: "scroll", x, y, phase, dx: distance * direction, dy: 0 });
        await sleep(34);
      }
    };
    await move(x + 147, 301);
    await sleep(330);
    await move(x, y, 650);
    await sleep(380);
    await swipe(-1);
    await sleep(1190);
    assert.equal((await call("windows.get", { window })).activeTab, "systems");
    await swipe(1);
    await sleep(920);
    assert.equal((await call("windows.get", { window })).activeTab, "core");
    await move(x + 147, 301, 610);
    await sleep(540);
  },
};
