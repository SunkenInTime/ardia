import assert from "node:assert/strict";
import { CHROME_PRESETS, kitchen, product, music } from "../workspaces.mjs";
import { mossOchre } from "../themes.mjs";

export default {
  spaces: [{ ...kitchen, theme: mossOchre }, product, music],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { topAppFolders: true, showTabHoverMenu: false },
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 3.6,
  clipAlt: "Timer hovers over Kettle until the two Kitchen tools fold into one Top Apps folder.",
  async act({ call, window, move, drag, sidebar, sleep }) {
    const folders = () => call("pins.folders", { window });
    assert.deepEqual(await folders(), []);
    await move(sidebar + 170, 260);
    await sleep(480);
    await move(sidebar * 0.75, 74, 650);
    await drag(sidebar * 0.25, 74, 620, 850);
    await sleep(850);
    const [folder] = await folders();
    assert.deepEqual(folder?.tabs.toSorted(), ["kettle", "timer"]);
    await move(sidebar / 2, 74, 470);
    await sleep(950);
    await move(sidebar + 120, 210, 610);
    await sleep(310);
  },
};
