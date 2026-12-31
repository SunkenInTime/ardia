import assert from "node:assert/strict";
import { CHROME_PRESETS, product, research, kitchen } from "../workspaces.mjs";
import { url } from "../seed.mjs";

const script = `
const button = document.createElement("button");
button.type = "button";
button.textContent = "Hide completed";
button.style.cssText = "font: inherit; color: inherit; background: transparent; border: 1px solid currentColor; border-radius: 8px; padding: 8px 16px; cursor: pointer";
button.addEventListener("click", () => {
  const done = document.querySelector("article:has(meter[value='100'])");
  done.hidden = !done.hidden;
  button.textContent = done.hidden ? "Show completed" : "Hide completed";
});
document.querySelector("main > p").after(button);
`;

export default {
  spaces: [product, research, kitchen],
  chrome: CHROME_PRESETS.softGlow,
  extraFiles: {
    "Scripts/.lock": "",
    "Scripts/generation": "1",
    "Scripts/extension/generation": "1",
    "Scripts/extension/manifest.json": {
      manifest_version: 3, name: "Ardia Scripts", version: "0.0.1",
      content_scripts: [{ matches: ["http://roadmap.example/*"], js: ["roadmap.js"], run_at: "document_idle", world: "ISOLATED" }],
    },
    "Scripts/extension/roadmap.js": script,
  },
  durationMin: 4,
  durationMax: 7,
  poster: 2.8,
  clipAlt: "A userscript adds a button to the roadmap that hides completed work and brings it back.",
  async setup({ call, page, instance, sleep }) {
    if (!await page.eval("Boolean(document.querySelector('main button'))")) {
      await sleep(900);
      await call("tabs.reload", { tab: "roadmap" });
      await sleep(800);
    }
    const button = await page.eval(`(() => {
      const b = document.querySelector("main button");
      const r = b.getBoundingClientRect();
      return { x: Math.round(r.x + r.width / 2), y: Math.round(r.y + r.height / 2), label: b.textContent };
    })()`);
    assert.equal(button.label, "Hide completed");
    return { instance, button };
  },
  async act({ call, move, sleep, instance, button, sidebar }) {
    const page = await instance.page(url("roadmap"));
    const { x, y } = button;
    try {
      await move(sidebar + 385, y + 178);
      await sleep(450);
      for (const hidden of [true, false]) {
        await move(sidebar + x, this.chrome.pageFrame + y, 570);
        await sleep(200);
        const click = await call("tabs.click", { tab: "roadmap", x, y });
        assert.equal(click.clicked, true);
        await sleep(520);
        assert.equal(await page.eval("document.querySelector('article').hidden"), hidden);
        await move(sidebar + 385, y + 178, 450);
        await sleep(665);
      }
    } finally {
      page.close();
    }
  },
};
