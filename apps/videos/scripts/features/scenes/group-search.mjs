import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, product, kitchen } from "../workspaces.mjs";
import { indigoVelvet } from "../themes.mjs";
import { warmTabs } from "./command-bar.mjs";

export default {
  spaces: [{ ...engineering, theme: indigoVelvet }, product, kitchen],
  chrome: CHROME_PRESETS.topToolbar,
  tileCheck: "skip",
  poster: 4.15,
  clipAlt: "The collapsed Infrastructure folder reveals its preview, filters to Service logs and opens the result.",
  async setup(ctx) {
    await warmTabs(ctx, "logs", "deploy", "core");
    const group = "engineering-folder";
    const result = await ctx.call("apply", { ops: [{ op: "group.update", group, collapsed: true }] });
    assert.ok(result.ok, JSON.stringify(result.error));
  },
  async act({ call, input, move, click, sleep, sidebar }) {
    const logs = () => call("tabs.get", { tab: "logs" });
    assert.equal((await logs()).active, false);
    await move(sidebar + 170, 394);
    await sleep(420);
    await move(114, 118, 680);
    await move(118, 118, 140);
    await sleep(1150);
    await click(sidebar + 110, 118);
    await input({ type: "focus_view" });
    await sleep(220);
    for (const text of "logs") {
      await input({ type: "insert_text", text });
      await sleep(130);
    }
    await sleep(870);
    await input({ type: "key", key: "enter" });
    await sleep(420);
    await move(sidebar + 153, 354, 600);
    await sleep(1010);
    const selected = await logs();
    assert.equal(selected.active, true);
    assert.equal(selected.group, "engineering-folder");
  },
};
