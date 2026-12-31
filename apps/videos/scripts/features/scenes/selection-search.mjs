import assert from "node:assert/strict";
import { CHROME_PRESETS, research, studio, music } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { commandScene } from "./command-bar.mjs";

export default commandScene({
  spaces: [research, studio, music],
  chrome: CHROME_PRESETS.borderless,
  settings: { showSelectionSearch: true, searchEngine: "custom", customSearchUrl: url("madeira") + "#search=%s" },
  poster: 2.55,
  clipAlt: "Selecting Madeira in Fern Atlas reveals a Search button that opens the local island guide.",
  async setup({ page, height, sidebar, instance }) {
    const { x, y, top, h } = await page.eval(`(() => {
      const node = document.querySelector("main p").firstChild;
      const start = node.textContent.indexOf("Madeira");
      const range = new Range();
      range.setStart(node, start);
      range.setEnd(node, start + 7);
      const r = range.getBoundingClientRect();
      return { x: Math.round(r.x + r.width / 2), y: Math.round(r.y + r.height / 2), top: r.top, h: innerHeight };
    })()`);
    const offset = Math.round((height - h) / 2);
    return { instance, word: { x, y }, target: [sidebar + x, offset + y], search: [sidebar + x, offset + Math.round(top) - 22] };
  },
  async act({ call, move, sleep, click, instance, word, target, search, active }) {
    await move(...target, 830);
    await sleep(260);
    await call("tabs.input", { tab: "herbarium", action: "dblclick", ...word });
    await sleep(960);
    const page = await instance.page(url("herbarium"));
    try {
      assert.equal(await page.eval("getSelection().toString().trim()"), "Madeira");
    } finally {
      page.close();
    }
    await click(...search);
    await sleep(1640);
    assert.equal((await active()).url, url("madeira") + "#search=Madeira");
  },
});
