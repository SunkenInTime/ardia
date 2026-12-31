import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, travel, music } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export default {
  spaces: [studio, travel, music].map(space => ({ ...space, icon: undefined })),
  chrome: CHROME_PRESETS.borderless,
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 2.7,
  clipAlt: "Hide Element outlines the Form Studio introduction. Pressing Return hides the paragraph and moves the artwork up.",
  async setup({ call, window, instance, width, height }) {
    const current = await call("windows.get", { window });
    assert.equal(current.kind, "normal");
    assert.equal(current.activeTab, "form");
    const { frame, visible, miniaturized } = await call("windows.geometry", { window });
    assert.ok(visible && !miniaturized, "Form Studio needs a visible scratch window");
    assert.deepEqual(frame.slice(2), [width, height]);
    return { instance, browserSize: frame.slice(2) };
  },
  async act({ call, instance, input, move, sleep, sidebar, width, height, browserSize }) {
    assert.deepEqual([width, height], browserSize, "ScreenCaptureKit did not select the full browser frame");
    const page = await instance.page(url("form"));
    try {
      const point = await page.eval(`(() => {
        const p = document.querySelector("main p");
        const box = p.getBoundingClientRect();
        const x = Math.round(box.left + box.width / 2);
        const y = Math.round(box.top + box.height / 2);
        return { x, y, w: innerWidth, h: innerHeight, hit: document.elementFromPoint(x, y) === p };
      })()`);
      assert.ok(point.hit);
      const left = width - point.w - this.chrome.pageFrame;
      const top = height - point.h - this.chrome.pageFrame;
      await move(sidebar + 365, 361);
      await sleep(520);
      await input({ type: "key", key: "cmd-shift-h" });
      await sleep(900);
      assert.ok(await page.eval('!!document.querySelector("ardia-element-picker")'), "Hide Element did not open");
      await move(left + point.x, top + point.y, 830);
      await call("tabs.input", { tab: "form", action: "move", x: point.x, y: point.y });
      await sleep(850);
      await input({ type: "key", key: "enter", native: true });
      await sleep(1290);
      assert.equal(await page.eval('!!document.querySelector("main p")?.getClientRects().length'), false);
      assert.ok(await page.eval('!!document.querySelector("main svg")?.getClientRects().length'));
      await move(sidebar + 278, 398, 590);
    } finally {
      page.close();
    }
  },
};
