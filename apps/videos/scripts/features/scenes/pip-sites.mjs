import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, editorial, kitchen } from "../workspaces.mjs";
import { indigoVelvet } from "../themes.mjs";
import { url } from "../seed.mjs";
import { startVideo } from "./picture-in-picture.mjs";

export default {
  spaces: [{ ...studio, theme: indigoVelvet }, editorial, kitchen],
  chrome: CHROME_PRESETS.arcSidebar,
  settings: { autoPictureInPicture: true, addressBarButtons: "always" },
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 3.8,
  clipAlt: "Site Controls shows Automatic Picture in Picture turned off for the Form Studio video while the browser-wide setting stays on.",
  async setup(ctx) {
    const { call } = ctx;
    const site = { origin: new URL(url("form")).origin, profile: studio.id };
    await startVideo(ctx);
    assert.ok((await call("sites.get", site)).autoPictureInPicture.isDefault);
    return { site };
  },
  async act({ call, move, click, sleep, sidebar, site, input }) {
    await move(sidebar + 405, 485);
    await sleep(550);
    await call("sites.set", { ...site, type: "autoPictureInPicture", value: "block" });
    await click(26, 63);
    await sleep(980);
    await move(sidebar + 201, 358, 720);
    await sleep(1640);
    assert.equal((await call("sites.get", site)).autoPictureInPicture.value, "block");
    assert.equal((await call("settings.get", { keys: ["autoPictureInPicture"] })).autoPictureInPicture, true);
    await input({ type: "key", key: "escape" });
    await move(sidebar + 405, 485, 690);
    await sleep(460);
  },
};
