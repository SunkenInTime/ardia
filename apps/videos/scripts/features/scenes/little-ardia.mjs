import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, product, kitchen } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export function littleScene({ spaces, page, external = false, prepare, ...scene }) {
  return {
    ...scene,
    spaces: spaces.map(space => ({ ...space, icon: undefined })),
    settings: { littleArdiaSize: [944, 590], ...scene.settings },
    captureWindow: "little",
    tileCheck: "skip",
    durationMin: 4,
    durationMax: 7,
    async setup({ call, sleep, instance, window: main }) {
      const before = await call("windows.get", { window: main });
      const profile = spaces[0].id;
      const address = url(page);
      let little;
      if (external) {
        const route = await call("airTraffic.test", { url: address, from: { name: "Mail" } });
        assert.equal(route.open, "littleArdia");
        const { opened } = await call("open_url", { url: address });
        assert.equal(opened, true);
        await sleep(700);
        const windows = await call("windows");
        const matches = windows.filter(w => w.kind === "little" && w.tabs.some(t => t.url === address));
        assert.equal(matches.length, 1);
        little = await call("windows.get", { window: matches[0].id });
      } else {
        little = await call("littleArdia.open", { profile, url: address });
      }
      assert.equal(little.kind, "little");
      assert.equal(little.tabs, 1);
      assert.equal(little.tabsShown, false);
      assert.notEqual(little.id, main);
      await sleep(950);
      const tab = little.activeTab;
      assert.equal((await call("tabs.get", { tab })).url, address);
      const extra = await prepare?.(instance, address);
      return { window: little.id, main, tab, before, ...extra };
    },
  };
}

export default littleScene({
  spaces: [{ ...engineering, pages: engineering.pages.filter(site => site.key !== "systems") }, product, kitchen],
  chrome: CHROME_PRESETS.arcSidebar,
  page: "core",
  poster: 4.1,
  clipAlt: "A single Little Ardia window switches from Core API Docs to System Architecture as a new address is entered in its bar.",
  async act({ call, input, move, sleep, window, width, height, tab }) {
    await move(Math.round(width * 0.63), Math.round(height * 0.6));
    await sleep(450);
    await move(Math.round(width / 2), 20, 650);
    await input({ type: "key", key: "cmd-l" });
    await sleep(450);
    for (const text of ["http://", "sys", "tems", ".example", "/"]) {
      await input({ type: "text", text });
      await sleep(180);
    }
    await sleep(560);
    await input({ type: "key", key: "enter" });
    await sleep(950);
    await move(width - 194, Math.round(height * 0.6), 710);
    await sleep(810);
    const little = await call("windows.get", { window });
    assert.equal(little.activeTab, tab);
    assert.equal(little.tabs, 1);
    assert.equal((await call("tabs.get", { tab })).url, url("systems"));
  },
});
