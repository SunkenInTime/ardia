import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, kitchen, music } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export default {
  spaces: [{ ...editorial, tiles: editorial.tiles.slice(0, 3) }, kitchen, music],
  chrome: CHROME_PRESETS.arcSidebar,
  settings: { newTabLinksOpenIn: "tab" },
  tileCheck: "skip",
  minMotion: 0.25,
  poster: 3.4,
  clipAlt: "Command-clicking Tea House Guide groups the new background page with Kyoto Journal.",
  async setup({ call, page, sidebar, height }) {
    const { values } = await call("settings.set", { values: { cmdClickCreatesTabGroup: true } });
    assert.equal(values.cmdClickCreatesTabGroup, true);
    const [x, y, h] = await page.eval(`(() => {
      const r = document.querySelector("a").getBoundingClientRect();
      return [Math.round(r.x + r.width / 2), Math.round(r.y + r.height / 2), innerHeight];
    })()`);
    return { link: { x, y }, target: [sidebar + x, y + (height - h) / 2] };
  },
  async act({ call, move, sleep, target, link, window, sidebar }) {
    const tab = "kyoto";
    assert.equal((await call("tabs.get", { tab })).group, null);
    await move(sidebar + 183, 387);
    await sleep(520);
    await move(...target, 760);
    await sleep(500);
    assert.equal((await call("tabs.click", { tab, ...link, modifiers: 4 })).clicked, true);
    await sleep(900);
    const pages = await call("tabs.list", { window, profile: editorial.id });
    const source = pages.find(row => row.id === tab);
    const guide = pages.find(row => row.url === url("teahouse"));
    assert.ok(guide, "Tea House Guide did not open");
    assert.equal(source.active, true);
    assert.ok(source.group);
    assert.equal(guide.group, source.group);
    assert.equal(guide.active, false);
    await move(sidebar + 48, 316, 780);
    await sleep(1370);
  },
};
