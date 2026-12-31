import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, editorial, kitchen } from "../workspaces.mjs";

export default {
  spaces: [travel, editorial, kitchen],
  chrome: CHROME_PRESETS.borderless,
  settings: { switchToExistingTab: "sameWindow", newTabLinksOpenIn: "tab" },
  poster: 3.3,
  clipAlt: "The island guide opens the existing Coastal Walks tab without adding another copy.",
  async setup({ page, call, sleep, sidebar, height }) {
    const [x, y, h] = await page.eval(`(() => {
      const link = document.querySelector("a");
      link.target = "_blank";
      const r = link.getBoundingClientRect();
      return [Math.round(r.x + r.width / 2), Math.round(r.y + r.height / 2), innerHeight];
    })()`);
    for (const tab of ["trails", "madeira"]) {
      await call("activate_tab", { tab });
      await sleep(720);
    }
    return { link: { x, y }, target: [sidebar + x, y + (height - h) / 2] };
  },
  async act({ call, move, sleep, link, target, window, sidebar }) {
    const rows = () => call("tabs.list", { window, profile: travel.id });
    const before = await rows();
    assert.equal(before.find(tab => tab.active)?.id, "madeira");
    await move(sidebar + 245, 418);
    await sleep(510);
    await move(...target, 770);
    await sleep(440);
    await call("tabs.click", { tab: "madeira", ...link });
    await sleep(1030);
    const after = await rows();
    assert.equal(after.find(tab => tab.active)?.id, "trails");
    assert.deepEqual(after.map(tab => tab.id).sort(), before.map(tab => tab.id).sort());
    await move(sidebar + 124, 342, 710);
    await sleep(1310);
  },
};
