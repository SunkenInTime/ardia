import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, engineering, studio } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export default {
  spaces: [{ ...travel, pages: travel.pages.filter(site => site.key !== "trails") }, engineering, studio],
  chrome: CHROME_PRESETS.softGlow,
  settings: { cmdClickCreatesTabGroup: false, newTabLinksOpenIn: "tab" },
  tileCheck: "skip",
  poster: 2.25,
  clipAlt: "A background link opens Coastal Walks, and clicking New Tab Created switches to the trail map.",
  async setup({ page, sidebar, height }) {
    const [x, y, h] = await page.eval(`(() => {
      const r = document.querySelector("a").getBoundingClientRect();
      return [Math.round(r.x + r.width / 2), Math.round(r.y + r.height / 2), innerHeight];
    })()`);
    return { link: { x, y }, target: [sidebar + x, y + (height - h) / 2] };
  },
  async act({ call, move, click, sleep, target, link, window, width, sidebar }) {
    await move(sidebar + 201, 418);
    await sleep(500);
    await move(...target, 660);
    await sleep(280);
    await call("tabs.click", { tab: "madeira", ...link, modifiers: 4 });
    await sleep(670);
    const tabs = await call("tabs.list", { window, profile: travel.id });
    const walks = tabs.find(row => row.url === url("trails"));
    assert.equal(walks.active, false);
    assert.equal(tabs.find(row => row.active)?.id, "madeira");
    await move(width / 2, 133, 600);
    await click(width / 2, this.chrome.pageFrame + 26);
    await sleep(850);
    assert.equal((await call("windows.get", { window })).activeTab, walks.id);
    await move(sidebar + 190, 349, 610);
    await sleep(620);
  },
};
