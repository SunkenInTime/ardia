import assert from "node:assert/strict";
import { CHROME_PRESETS, research, product, editorial } from "../workspaces.mjs";
import { mossOchre } from "../themes.mjs";

export default {
  spaces: [{ ...research, theme: mossOchre }, product, editorial],
  chrome: CHROME_PRESETS.borderless,
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 3.65,
  clipAlt: "A selection rectangle frames the fern illustration in the page capture tool, with its dimensions visible before dismissal.",
  async setup({ page, sidebar, height }) {
    const [x, y, w, h, inner] = await page.eval(`(() => {
      const r = document.querySelector("main svg").getBoundingClientRect();
      return [r.left, r.top, r.width, r.height, innerHeight].map(Math.round);
    })()`);
    assert.ok(w > 300 && h > 200 && y > 0 && y + h <= inner);
    const top = y + Math.round((height - inner) / 2);
    return { start: [sidebar + x, top], end: [sidebar + x + w, top + h] };
  },
  async act({ call, input, move, sleep, window, start, end }) {
    const tab = (await call("windows.get", { window })).activeTab;
    assert.equal(tab, "herbarium");
    await move(start[0] - 136, start[1] + 280);
    await sleep(510);
    const request = await input({ type: "key", key: "cmd-shift-2" });
    assert.ok(request.queued > 0 && request.window === window);
    await sleep(780);
    await move(...start, 730);
    await move(...start, 0, "down");
    await sleep(140);
    await move(...end, 1220, "drag");
    await sleep(1050);
    const cancel = await input({ type: "key", key: "escape" });
    assert.ok(cancel.queued > 0 && cancel.window === window);
    await sleep(400);
    await move(...end, 0, "up");
    await move(start[0] - 136, start[1] + 280, 620);
    await sleep(420);
    assert.equal((await call("tabs.get", { tab })).active, true);
  },
};
