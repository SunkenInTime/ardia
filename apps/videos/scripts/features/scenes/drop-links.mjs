import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, research, product } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { apply } from "./cli-tabs.mjs";

export default {
  spaces: [{ ...editorial, tiles: editorial.tiles.slice(0, 3) }, research, product],
  chrome: CHROME_PRESETS.borderless,
  tileCheck: "skip",
  minMotion: 0.1,
  poster: 3.7,
  clipAlt: "The Tea House Guide link appears below the last sidebar row as a background tab while Kyoto Journal stays open.",
  async setup({ page, sidebar, height }) {
    const [href, x, y, h] = await page.eval(`(() => {
      const link = document.querySelector("a");
      const r = link.getBoundingClientRect();
      return [link.href, Math.round(r.x + r.width / 2), Math.round(r.y + r.height / 2), innerHeight];
    })()`);
    assert.equal(href, url("teahouse"));
    return { href, target: [sidebar + x, y + (height - h) / 2] };
  },
  async act({ call, move, sleep, target, href, window, sidebar }) {
    const rows = () => call("tabs.list", { window, profile: editorial.id });
    const before = await rows();
    assert.ok(!before.some(row => row.url === url("teahouse")));
    await move(sidebar + 169, 364);
    await sleep(410);
    await move(...target, 690);
    await sleep(410);
    await move(112, 512, 1070);
    await sleep(430);
    const [{ tabs: [added] }] = await apply(call, {
      op: "open", window, urls: [href], after: before.at(-1).id, activate: false,
    });
    await sleep(850);
    const after = await rows();
    assert.equal(after.length, before.length + 1);
    assert.equal(after.at(-1).id, added);
    assert.equal(after.at(-1).url, url("teahouse"));
    assert.equal(after.at(-1).pinned, null);
    assert.equal(after.find(row => row.active)?.id, "kyoto");
    await move(sidebar + 136, 392, 610);
    await sleep(520);
  },
};
