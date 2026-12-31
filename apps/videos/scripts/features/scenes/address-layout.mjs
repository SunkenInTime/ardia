import assert from "node:assert/strict";
import { CHROME_PRESETS, product, engineering, studio } from "../workspaces.mjs";

export default {
  spaces: [product, engineering, studio],
  chrome: CHROME_PRESETS.topToolbar,
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 2.4,
  clipAlt: "The roadmap expands upward as the address field moves above the sidebar tabs, then returns to the toolbar.",
  async act({ call, move, sleep, sidebar, width }) {
    const center = (width + sidebar) / 2;
    await move(center, 128);
    await move(center, 24, 560);
    await sleep(370);
    for (const addressBar of ["sidebar", "toolbar"]) {
      const { values } = await call("settings.set", { values: { addressBar } });
      assert.equal(values.addressBar, addressBar);
      await move(...(addressBar === "sidebar" ? [sidebar / 2, 65] : [center, 24]), 770);
      await sleep(940);
    }
    await move(center, 128, 520);
    await sleep(260);
  },
};
