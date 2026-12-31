import assert from "node:assert/strict";
import { CHROME_PRESETS, research, kitchen, studio } from "../workspaces.mjs";
import { mossOchre } from "../themes.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";

export default settingsScene({
  spaces: [{ ...research, theme: mossOchre }, kitchen, studio],
  chrome: CHROME_PRESETS.softGlow,
  pane: "general",
  extraFiles: {
    "config/plugins/field-notes/plugin.json": {
      manifest: 3, id: "field-notes", name: "Field Notes", version: "1.0.0",
      description: "Collect references for a field survey.", main: "main.js",
      contributes: { commands: [{ id: "field-notes.open", title: "Field Notes: Open" }] },
    },
    "config/plugins/field-notes/main.js": "export default {};\n",
  },
  poster: 3.9,
  clipAlt: "Settings opens the Plugins pane with official plugins and a local Field Notes plugin.",
  async act({ call, search, move, width, sleep }) {
    await search("your plugins");
    await move(width - 242, 305, 670);
    await sleep(1210);
    const { windows } = await call("debug.windows");
    assert.ok(windows.some(row => row.category === "settings" && row.first_frame_drawn));
  },
});
