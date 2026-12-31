import assert from "node:assert/strict";
import { CHROME_PRESETS, product, music, research } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { commandScene } from "./command-bar.mjs";
import { waitForPage } from "./enter-destination.mjs";

const rows = [
  { title: "Design studio", url: url("form") },
  { title: "API reference", url: url("core") },
  { title: "System architecture", url: url("systems") },
];

export default commandScene({
  spaces: [product, music, research],
  chrome: CHROME_PRESETS.softGlow,
  settings: { omniboxProviders: [{ title: "Team", keyword: "team", rows }] },
  poster: 2.15,
  clipAlt: "The team keyword lists three project links and filtering for API opens the reference.",
  async setup({ instance }) {
    return { instance };
  },
  async act(ctx) {
    const { key, type, sleep, active, cut } = ctx;
    await key("cmd-l", 420);
    await type("team", 137);
    await key("space", 1070);
    await type("api", 190);
    await sleep(830);
    await cut(async () => {
      await key("enter", 100);
      await waitForPage(ctx, "core");
    });
    await sleep(1210);
    assert.equal((await active()).url, url("core"));
  },
});
