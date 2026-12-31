import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, product, kitchen } from "../workspaces.mjs";

export default {
  spaces: [studio, product, kitchen],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { addressBarButtons: "hover", addressBarAction: "copyLink" },
  tileCheck: "skip",
  minMotion: 0.02,
  durationMin: 4,
  durationMax: 7,
  poster: 2.3,
  clipAlt: "Hovering over the address reveals Copy Link, which changes to Bookmark and then Find on Page.",
  async act({ call, sleep, move, sidebar, width }) {
    const center = (width + sidebar) / 2;
    await move(center - 30, 153);
    await sleep(380);
    await move(center, 23, 650);
    await sleep(740);
    for (const addressBarAction of ["bookmark", "findOnPage", "copyLink"]) {
      const { values } = await call("settings.set", { values: { addressBarAction } });
      assert.equal(values.addressBarAction, addressBarAction);
      await sleep(980);
    }
    await move(center - 30, 153, 650);
    await sleep(370);
  },
};
