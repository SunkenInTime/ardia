import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, editorial, kitchen } from "../workspaces.mjs";

export async function swipe({ input, sleep, sidebar }, direction) {
  const step = (phase, dx) => ({ type: "scroll", native: true, x: sidebar / 2, y: 430, phase, dx });
  await input(step("mayBegin", 0), step("began", direction * 8));
  for (const distance of [14, 26, 38, 46, 42, 30, 18, 10]) {
    await sleep(25);
    await input(step("changed", direction * distance));
  }
  await input(step("ended", 0));
}

export async function warmProfiles({ call, window, sleep }, ...spaces) {
  for (const { id: profile } of spaces) {
    await call("windows.switchProfile", { window, profile });
    await sleep(750);
  }
}

export default {
  spaces: [studio, editorial, kitchen],
  chrome: CHROME_PRESETS.softGlow,
  tileCheck: "switch",
  durationMin: 4,
  durationMax: 7,
  poster: 2.1,
  clipAlt: "A sideways swipe slides the Studio sidebar into Editorial, then a reverse swipe brings Studio back.",
  async setup(ctx) {
    await warmProfiles(ctx, editorial, studio);
  },
  async act(ctx) {
    const { call, move, sidebar, sleep, window } = ctx;
    await move(sidebar + 160, 370);
    await sleep(400);
    await move(sidebar / 2, 430, 630);
    for (const [direction, target] of [[-1, editorial], [1, studio]]) {
      await swipe(ctx, direction);
      await sleep(1350);
      assert.equal((await call("windows.get", { window })).profile, target.id);
    }
    await move(sidebar + 160, 370, 650);
    await sleep(350);
  },
};
