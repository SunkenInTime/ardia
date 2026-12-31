import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, studio, travel } from "../workspaces.mjs";
import { url } from "../seed.mjs";

const paragraphs = [
  "At the foot of the hill a bicycle rattled over a drain cover. By the time we reached the first bend, the sound had given way to water running through the shallow channels on either side of the lane.",
  "We took the quieter path behind the shops. From here the roofs looked almost level, their rows of grey tiles catching a last line of light. A shopkeeper lifted a blue curtain from its rail and folded it twice over one arm.",
  "The first lantern came on while we were looking west. Its reflection in the glass of a closed tea house made a second lantern in the dark room beyond. For a minute we could see the whole street twice.",
  "At the next corner we turned downhill. A baker was bringing in a wooden sign, and a few warm loaves were still on the shelf. We bought one to share by the river on the walk home.",
];

export default {
  spaces: [editorial, studio, travel],
  chrome: CHROME_PRESETS.borderless,
  settings: { readerFont: "serif" },
  durationMin: 4,
  durationMax: 7,
  poster: 2.6,
  clipAlt: "Reader turns an illustrated Kyoto Journal story into a single column of serif text, then brings back the original page.",
  async setup({ page, instance }) {
    const count = await page.eval(`(() => {
      const article = document.querySelector("article");
      article.style.display = "block";
      article.prepend(document.querySelector("h1"));
      article.insertBefore(document.querySelector("svg"), article.querySelector("p"));
      for (const text of ${JSON.stringify(paragraphs)}) {
        const p = document.createElement("p");
        p.textContent = text;
        article.querySelector("a").before(p);
      }
      document.title = article.querySelector("h1").textContent;
      return article.innerText.length;
    })()`);
    assert.ok(count > 800);
    return { instance };
  },
  async act({ instance, input, sleep, move, width, height }) {
    const page = await instance.page(url("kyoto"));
    try {
      await move(width - 113, height - 175);
      await sleep(960);
      for (const active of [true, false]) {
        await input({ type: "key", key: "alt-cmd-r" });
        await sleep(920);
        assert.equal(await page.eval('Boolean(document.querySelector("ardia-reader"))'), active);
        await move(width - 113, active ? 225 : height - 175, 820);
        await sleep(active ? 1050 : 340);
      }
    } finally {
      page.close();
    }
  },
};
