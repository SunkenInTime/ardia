import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, studio, music } from "../workspaces.mjs";

export default {
  spaces: [engineering, studio, music],
  chrome: CHROME_PRESETS.borderless,
  settings: { showTabHoverMenu: false },
  tileCheck: "skip",
  minMotion: 0.18,
  poster: 3.3,
  clipAlt: "A Diagnostics folder with Perf Traces and Schema Diff appears inside Release prep.",
  async setup({ call }) {
    const made = await call("apply", { ops: [{
      op: "group.create", tabs: ["systems", "release"], name: "Release prep", pinned: false, collapsed: false,
    }] });
    assert.ok(made.ok, JSON.stringify(made.error));
    return { parent: made.results[0].group };
  },
  async act({ call, move, sleep, window, parent, sidebar }) {
    await move(sidebar + 142, 370);
    await sleep(460);
    await move(105, 450, 610);
    await sleep(430);
    const made = await call("apply", { ops: [{
      op: "group.create", parent, tabs: ["traces", "schema"], name: "Diagnostics", color: "cyan", collapsed: false,
    }] });
    assert.ok(made.ok, JSON.stringify(made.error));
    await move(104, 395, 560);
    await sleep(1150);
    const { windows } = await call("workspace", { window, profile: engineering.id });
    const folder = windows[0].spaces[0].tabs.find(item => item.id === parent);
    const nested = folder.items.find(item => item.id === made.results[0].group);
    assert.equal(nested.parent, parent);
    assert.deepEqual(nested.items.map(item => item.id).sort(), ["schema", "traces"]);
    await move(sidebar + 121, 365, 640);
    await sleep(870);
  },
};
