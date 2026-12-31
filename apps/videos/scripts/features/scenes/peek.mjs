import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, kitchen, music } from "../workspaces.mjs";
import { url } from "../seed.mjs";

const openGuide = (call, link) => call("tabs.click", { tab: "kyoto", ...link, modifiers: 8 });

export default {
  spaces: [{ ...editorial, tiles: editorial.tiles.slice(0, 2) }, kitchen, music],
  chrome: CHROME_PRESETS.borderless,
  poster: 2.6,
  async setup({ call, sleep, page, instance, sidebar, height }) {
    const { x, y, w, h } = await page.eval(`(() => {
      const r = document.querySelector("a").getBoundingClientRect();
      return { x: Math.round(r.x + r.width / 2), y: Math.round(r.y + r.height / 2), w: innerWidth, h: innerHeight };
    })()`);
    const link = { x, y };
    const top = (height - h) / 2;
    const rest = [sidebar + Math.round(w * 0.55), top + Math.round(h * 0.6)];
    await openGuide(call, link);
    await sleep(1500);
    const guide = await instance.page(url("teahouse"));
    let close;
    try {
      const [mw, mh] = await guide.eval("[innerWidth, innerHeight]");
      close = [Math.round(sidebar + (w + mw) / 2 - 14), Math.round((height - mh - this.chrome.pageFrame) / 2)];
    } finally {
      guide.close();
    }
    await call("peek.close", { tab: "kyoto" });
    await call("tabs.input", { tab: "kyoto", action: "move", x: rest[0] - sidebar, y: rest[1] - top });
    return { link, target: [sidebar + x, top + y], rest, close, sidebar, top };
  },
  async act({ call, move, sleep, link, target, rest, close, sidebar, top }) {
    await move(...rest);
    await sleep(340);
    await move(...target, 690);
    await sleep(140);
    await openGuide(call, link);
    await sleep(480);
    await call("tabs.input", { tab: "kyoto", action: "move", x: rest[0] - sidebar, y: rest[1] - top });
    await sleep(620);
    const [peek] = await call("peek.list");
    assert.equal(peek?.url, url("teahouse"));
    await move(close[0] - 170, rest[1], 750);
    await sleep(800);
    await move(...close, 650);
    await sleep(180);
    await call("peek.close", { tab: "kyoto" });
    await call("tabs.input", { tab: "kyoto", action: "move", x: close[0] - sidebar, y: close[1] - top });
    await sleep(490);
    assert.deepEqual(await call("peek.list"), []);
    await move(...rest, 700);
    await sleep(200);
  },
};
