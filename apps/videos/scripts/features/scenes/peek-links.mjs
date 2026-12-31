import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, music, studio } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export default {
  spaces: [editorial, music, studio],
  chrome: CHROME_PRESETS.softGlow,
  settings: { peekLinksToOtherSites: true, newTabLinksOpenIn: "tab" },
  durationMin: 4,
  durationMax: 7,
  poster: 2.9,
  clipAlt: "A regular click in the pinned Kyoto Journal opens the Tea House Guide in Peek. Dismissing the card leaves the pin on its original page.",
  async setup({ call, page, sidebar, height }) {
    const result = await call("apply", { ops: [{ op: "tab.pin", tabs: ["kyoto"], as: "row" }] });
    assert.ok(result.ok, JSON.stringify(result.error));
    const [x, y, h] = await page.eval(`(() => {
      const r = document.querySelector("a").getBoundingClientRect();
      return [Math.round(r.x + r.width / 2), Math.round(r.y + r.height / 2), innerHeight];
    })()`);
    return { link: { x, y }, target: [sidebar + x, y + Math.round((height - h) / 2)] };
  },
  async act({ call, move, sleep, target, link, sidebar, height }) {
    const source = await call("tabs.get", { tab: "kyoto" });
    assert.equal(source.pinned, "row");
    await move(sidebar + 220, 290);
    await sleep(450);
    await move(...target, 680);
    await sleep(240);
    await call("tabs.click", { tab: source.id, ...link });
    await sleep(1080);
    const [peek] = await call("peek.list");
    assert.equal(peek?.source, source.id);
    assert.equal(peek.url, url("teahouse"));
    await move(sidebar + 115, height - 165, 720);
    await sleep(760);
    await call("peek.close", { tab: source.id });
    await sleep(940);
    assert.deepEqual(await call("peek.list"), []);
    assert.equal((await call("tabs.get", { tab: source.id })).url, source.url);
  },
};
