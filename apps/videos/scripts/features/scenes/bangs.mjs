import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, kitchen, product } from "../workspaces.mjs";
import { commandScene } from "./command-bar.mjs";

export default commandScene({
  spaces: [engineering, kitchen, product],
  chrome: CHROME_PRESETS.rightSidebar,
  tileCheck: "skip",
  poster: 2,
  clipAlt: "The same React query previews GitHub with !gh at the start and Wikipedia with !w at the end.",
  async act({ key, type, sleep, active }) {
    await key("cmd-l", 380);
    await type("!gh react", 106);
    await sleep(1060);
    await key("cmd-a", 170);
    await type("react !w", 108);
    await sleep(1260);
    await key("escape", 620);
    assert.equal((await active()).id, "core");
  },
});
