import assert from "node:assert/strict";
import { CHROME_PRESETS, research, studio, product } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export default {
  spaces: [research, studio, product].map(space => ({ ...space, icon: undefined })),
  chrome: CHROME_PRESETS.arcSidebar,
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  settings: { addressBarButtons: "always" },
  poster: 2.5,
  clipAlt: "The sliders beside the Fern Atlas address open Site Controls, including the site’s muted sound setting.",
  async setup({ call }) {
    const site = { profile: research.id, origin: new URL(url("herbarium")).origin };
    await call("sites.set", { ...site, type: "sound", value: "block" });
    return { site };
  },
  async act({ call, site, move, click, sidebar, sleep, input }) {
    assert.equal((await call("sites.get", site)).sound.value, "block");
    await move(sidebar + 370, 455);
    await sleep(530);
    await click(26, 63);
    await sleep(930);
    await move(sidebar + 187, 344, 810);
    await sleep(1470);
    await input({ type: "key", key: "escape" });
    await move(sidebar + 388, 453, 580);
    assert.equal((await call("status")).activeTab, "herbarium");
  },
};
