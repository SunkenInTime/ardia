import assert from "node:assert/strict";
import { CHROME_PRESETS, product, engineering, studio } from "../workspaces.mjs";
import { findCommand } from "./install-page.mjs";

export default findCommand({
  spaces: [product, engineering, studio],
  chrome: CHROME_PRESETS.topToolbar,
  command: "taskManager",
  title: "Task Manager",
  clipAlt: "The Command Bar finds Task Manager over the roadmap, showing where to check tab activity.",
  async setup({ call, window }) {
    const { windows } = await call("workspace", { window, profile: product.id, usage: true });
    const row = windows[0].spaces[0].tabs.find(tab => tab.id === "roadmap");
    assert.ok(row?.pid > 0);
    assert.ok(Number.isFinite(row.cpu) && Number.isFinite(row.memory));
  },
});
