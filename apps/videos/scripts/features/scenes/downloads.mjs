import assert from "node:assert/strict";
import { join } from "node:path";
import { CHROME_PRESETS, kitchen, research, engineering } from "../workspaces.mjs";

export async function prepareDownload({ page, call, instance, window, sidebar, height }, filename) {
  const { profile, activeTab: tab } = await call("windows.get", { window });
  const folder = join(instance.data, "Downloads");
  const prefs = await call("downloads.setSettings", { profile, folder, askWhereToSave: false });
  assert.equal(prefs.folder, folder);
  assert.equal(prefs.askWhereToSave, false);
  const [x, y, inner] = await page.eval(`(() => {
    const main = document.querySelector("main");
    const link = document.createElement("a");
    link.download = ${JSON.stringify(filename)};
    link.href = URL.createObjectURL(new Blob([main.innerText], { type: "text/plain" }));
    link.textContent = "Download notes";
    main.append(link);
    link.scrollIntoView({ block: "nearest" });
    const r = link.getBoundingClientRect();
    return [r.left + r.width / 2, r.top + r.height / 2, innerHeight].map(Math.round);
  })()`);
  assert.ok(y > 0 && y < inner);
  return { link: { tab, x, y }, target: [sidebar + x, y + Math.round((height - inner) / 2)], file: join(folder, filename) };
}

export async function finishedFile(call, file) {
  const { items } = await call("downloads.list", { state: "finished" });
  const item = items.find(item => item.path === file);
  assert.ok(item && item.received > 0 && !item.dangerous, `Expected a finished download at ${file}`);
  return item;
}

export default {
  spaces: [kitchen, research, engineering],
  chrome: CHROME_PRESETS.arcSidebar,
  tileCheck: "skip",
  minMotion: 0.5,
  durationMin: 4,
  durationMax: 7,
  poster: 3.75,
  clipAlt: "Downloading sourdough notes opens the Downloads panel with the finished file beside the recipe.",
  async setup(ctx) {
    return prepareDownload(ctx, "Sourdough Timing.txt");
  },
  async act({ call, move, sleep, input, link, target, file, height, sidebar }) {
    await move(sidebar + 420, 290);
    await sleep(520);
    await move(...target, 850);
    await sleep(320);
    assert.equal((await call("tabs.click", link)).clicked, true);
    await sleep(1050);
    await finishedFile(call, file);
    await move(126, height - 146, 740);
    await sleep(1170);
    await input({ type: "key", key: "escape" });
    await move(sidebar + 420, 290, 710);
    await sleep(410);
  },
};
