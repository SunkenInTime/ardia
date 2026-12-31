import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, engineering, research } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { commandScene } from "./command-bar.mjs";

export default commandScene({
  spaces: [studio, engineering, research],
  chrome: CHROME_PRESETS.rightSidebar,
  tileCheck: "skip",
  settings: { newTabOpens: "page", newTabUrl: url("roadmap") },
  poster: 1.9,
  clipAlt: "The new-tab shortcut opens a Q4 Roadmap dashboard, and closing it returns to Form Studio.",
  async act({ key, active, state, before }) {
    await key("cmd-t", 2510);
    assert.equal((await active()).url, url("roadmap"));
    assert.equal((await state()).tabs, before.tabs + 1);
    await key("cmd-w", 1580);
    assert.equal((await active()).id, "form");
  },
});
