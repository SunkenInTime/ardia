import assert from "node:assert/strict";
import { CHROME_PRESETS, product, research, engineering } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { commandScene, warmTabs } from "./command-bar.mjs";

export default commandScene({
  spaces: [product, research, engineering],
  chrome: CHROME_PRESETS.arcSidebar,
  settings: { newTabOpens: "commandBar", commandBarSwitchToTab: true },
  poster: 3.6,
  clipAlt: "Typing the address of Metrics Board puts Switch to Tab first and returns to the existing tab.",
  async setup(ctx) {
    await warmTabs(ctx, "metrics", "roadmap");
  },
  async act({ key, type, sleep, state, before }) {
    await key("cmd-t", 570);
    await type(url("metrics"), 87);
    await sleep(1210);
    await key("enter", 1180);
    const after = await state();
    assert.equal(after.activeTab, "metrics");
    assert.equal(after.tabs, before.tabs);
  },
});
