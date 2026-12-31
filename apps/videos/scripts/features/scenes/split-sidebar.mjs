import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, studio, kitchen } from "../workspaces.mjs";
import { indigoVelvet } from "../themes.mjs";

export default {
  spaces: [{ ...engineering, theme: indigoVelvet }, studio, kitchen],
  chrome: CHROME_PRESETS.topToolbar,
  tileCheck: "skip",
  settings: { tabHold: "split", showTabHoverMenu: false },
  durationMin: 4,
  durationMax: 7,
  poster: 3.5,
  clipAlt: "Dragging System Architecture onto the right half of the Core API Docs row pairs the pages in the sidebar.",
  async setup({ call, sleep }) {
    for (const tab of ["systems", "core"]) {
      await call("activate_tab", { tab });
      await sleep(650);
    }
    assert.deepEqual(await call("splits.list"), []);
  },
  async act({ call, move, drag, sleep, sidebar }) {
    await move(sidebar + 175, 420);
    await sleep(400);
    await move(sidebar / 2, 283, 610);
    await sleep(230);
    await drag(Math.round(sidebar * 0.76), 246, 690, 650);
    await sleep(850);
    const [split] = await call("splits.list");
    assert.deepEqual(split?.tabs, ["core", "systems"]);
    await move(sidebar + 355, 370, 750);
    await sleep(960);
  },
};
