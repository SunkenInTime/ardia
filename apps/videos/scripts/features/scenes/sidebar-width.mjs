import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, research, kitchen } from "../workspaces.mjs";

export async function sidebarWidth(call) {
  return (await call("settings.get", { keys: ["sidebarWidth"] })).sidebarWidth;
}

export default {
  spaces: [engineering, research, kitchen],
  chrome: CHROME_PRESETS.softGlow,
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 2.55,
  clipAlt: "Dragging the sidebar edge widens the Engineering tab list. A double-click resets it to the theme’s width.",
  async act({ call, move, drag, sleep, input, sidebar }) {
    const y = 446;
    await move(480, 375);
    await sleep(520);
    await move(sidebar, y, 620);
    await drag(sidebar + 110, y, 910);
    await sleep(880);
    const wide = await sidebarWidth(call);
    assert.ok(wide > sidebar + 85);
    await input({ type: "click", native: true, x: wide, y, clicks: 2 });
    await sleep(840);
    assert.equal(await sidebarWidth(call), 190);
    await move(470, 340, 590);
    await sleep(410);
  },
};
