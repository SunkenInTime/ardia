import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, music, kitchen } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export default {
  spaces: [editorial, music, kitchen],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { searchSuggestions: false },
  extraEnv: { ARDIA_TEST: "appMenu" },
  extraFiles: { "menu.json.pick": "pasteAndGo" },
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 3.1,
  clipAlt: "Right-clicking the address bar triggers Paste and Go, navigating Kyoto Journal to Tea House Guide.",
  async setup({ call, window, instance, input, sleep }) {
    const tracked = url("teahouse") + "?utm_source=demo";
    const { tab } = await call("new_tab", { window, url: tracked });
    try {
      const loaded = await instance.page(t => t.url === tracked && t.title.length > 0);
      loaded.close();
      await sleep(350);
      await input({ type: "key", key: "cmd-l" });
      await sleep(220);
      await input({ type: "key", key: "cmd-c" });
      await sleep(220);
      await input({ type: "key", key: "escape" });
      await sleep(160);
    } finally {
      await call("close_tab", { tab });
    }
    await call("activate_tab", { tab: "kyoto" });
    await sleep(450);
  },
  async act({ call, window, move, input, width, sidebar, sleep, cut }) {
    const x = Math.round(sidebar + (width - sidebar) * 0.28);
    await move(x + 120, 140);
    await sleep(700);
    await move(x, 28, 720);
    await sleep(600);
    await cut(async () => {
      await input({ type: "click", x, y: 28, button: "right" });
      await sleep(900);
    });
    await sleep(1500);
    const { activeTab } = await call("windows.get", { window });
    const tab = await call("tabs.get", { tab: activeTab });
    assert.equal(tab.id, "kyoto");
    assert.equal(tab.url, url("teahouse"));
    await move(x + 120, 220, 620);
    await sleep(500);
  },
};
