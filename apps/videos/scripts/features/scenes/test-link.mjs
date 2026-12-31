import assert from "node:assert/strict";
import { CHROME_PRESETS, product, studio, engineering } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";
import { showRouting } from "./link-routing.mjs";

export default settingsScene({
  spaces: [product, studio, engineering],
  chrome: CHROME_PRESETS.topToolbar,
  pane: "automations",
  poster: 4.5,
  clipAlt: "Typing https://core.example into Test a link previews a tab in Engineering without opening the site.",
  async setup({ call }) {
    const rule = await call("airTraffic.addRule", { when: { kind: "site", host: "core.example" }, profile: engineering.id });
    assert.equal(rule.profileId, engineering.id);
  },
  async act(ctx) {
    const { call, click, move, sleep, type, height } = ctx;
    const before = await call("list_tabs");
    await showRouting(ctx);
    await click(416, height - 193);
    await sleep(180);
    const url = "https://core.example";
    await type(url, 89);
    await move(524, height - 149, 500);
    const result = await call("airTraffic.test", { url });
    assert.equal(result.profileName, engineering.name);
    assert.equal(result.open, "tab");
    assert.deepEqual((await call("list_tabs")).map(t => t.id), before.map(t => t.id));
    await sleep(1360);
  },
});
