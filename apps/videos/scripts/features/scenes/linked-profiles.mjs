import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, product, engineering } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { applyTabs } from "./top-apps.mjs";

export async function linkSpace({ call, window, sleep }, source, target, shareTopApps = false) {
  if (shareTopApps) await call("profiles.update", { profile: source.id, shareTopApps });
  const { id } = await call("profiles.create", {
    name: target.name, color: target.color, shareDataWith: source.id, shareTopApps,
  });
  await call("profiles.setLook", { profile: id, theme: target.theme });
  await call("windows.switchProfile", { window, profile: id });
  await applyTabs(call, { op: "open", window, profile: id, urls: target.pages.map(site => url(site.key)), activate: true });
  await sleep(850);
  await call("windows.switchProfile", { window, profile: source.id });
  await sleep(800);
  return id;
}

export default {
  spaces: [studio, engineering],
  chrome: CHROME_PRESETS.softGlow,
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 2.8,
  clipAlt: "Form Studio opens in two linked Spaces. Product has its own project tabs while Studio keeps its design tools.",
  async setup(ctx) {
    const { page, instance } = ctx;
    await page.eval("localStorage.setItem('project', 'Form Studio')");
    const originalTarget = (await instance.pageTarget(url("form"))).id;
    const target = { ...product, pages: [studio.pages[0], ...product.pages.slice(0, 3)] };
    const linked = await linkSpace(ctx, studio, target);
    return { linked, instance, originalTarget };
  },
  async act({ call, window, move, click, sidebar, height, sleep, linked, instance, originalTarget }) {
    const original = await call("windows.get", { window });
    await move(sidebar / 2, height - 146);
    await sleep(600);
    await click(sidebar / 2 + 12, height - 22);
    await move(sidebar / 2, height - 92, 410);
    await sleep(1090);
    const current = await call("windows.get", { window });
    assert.equal(current.profile, linked);
    assert.notEqual(current.activeTab, original.activeTab);
    assert.equal((await call("tabs.get", { tab: current.activeTab })).url, url("form"));
    assert.ok((await call("profiles.list")).find(p => p.id === linked).sharesDataWith.includes(studio.id));
    const other = await instance.page(t => t.id !== originalTarget && t.url === url("form") && t.title === "Form Studio");
    try {
      assert.equal(await other.eval("localStorage.getItem('project')"), "Form Studio");
    } finally {
      other.close();
    }
    await click(sidebar / 2 - 12, height - 22);
    await move(sidebar + 120, 540, 620);
    await sleep(970);
    assert.equal((await call("windows.get", { window })).activeTab, original.activeTab);
  },
};
