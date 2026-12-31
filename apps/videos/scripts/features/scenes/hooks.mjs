import assert from "node:assert/strict";
import { CHROME_PRESETS, music, editorial, research } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";

export default settingsScene({
  spaces: [music, editorial, research],
  chrome: CHROME_PRESETS.arcSidebar,
  pane: "general",
  extraFiles: {
    "config/hooks.json": {
      hooks: [{ name: "Send proofs to Editorial", on: "link.opening", match: "https://proofs.example/*", route: { profile: "Editorial" } }],
    },
  },
  poster: 4.1,
  clipAlt: "Automation rules shows a pending hook for routing proof links to Editorial.",
  async act({ call, search, width, height, move, sleep }) {
    await search("automation rules");
    await move(width - 195, height - 98, 630);
    await sleep(1250);
    const route = await call("airTraffic.test", { url: "https://proofs.example/" });
    assert.notEqual(route.profileName, editorial.name);
  },
});
