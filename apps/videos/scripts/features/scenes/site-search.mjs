import assert from "node:assert/strict";
import { CHROME_PRESETS, research, engineering, travel } from "../workspaces.mjs";
import { commandScene } from "./command-bar.mjs";

const site = { id: "atlas", name: "Fern Atlas", keyword: "fern", url: "http://herbarium.example/#:~:text=%s" };

export default commandScene({
  spaces: [research, engineering, travel],
  chrome: CHROME_PRESETS.arcSidebar,
  settings: { customSiteSearches: [site] },
  poster: 3.4,
  clipAlt: "Typing fern and pressing Tab scopes the Command Bar to Fern Atlas for a search for laurel.",
  async act({ key, type, sleep, call, active }) {
    const sites = await call("search.sites", {});
    assert.ok(sites.some(entry => entry.keyword === site.keyword && entry.name === site.name));
    await key("cmd-l", 490);
    await type(site.keyword, 150);
    await key("tab", 780);
    await type("laurel", 128);
    await sleep(1170);
    await key("escape", 640);
    assert.equal((await active()).id, "herbarium");
  },
});
