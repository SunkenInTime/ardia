import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, studio, research } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export function commandScene({ spaces, chrome, settings, act, ...options }) {
  return {
    spaces: spaces.map(space => ({ ...space, icon: undefined })),
    chrome,
    settings: { commandBarPlacement: "centred", searchSuggestions: false, ...settings },
    tileCheck: "skip",
    durationMin: 4,
    durationMax: 7,
    ...options,
    async act(ctx) {
      const { call, window, width, height, input, move, sleep } = ctx;
      const state = () => call("windows.get", { window });
      const active = async () => call("tabs.get", { tab: (await state()).activeTab });
      const send = async action => {
        const queued = await input(action);
        assert.equal(queued.window, window);
        assert.ok(queued.queued > 0);
      };
      const key = async (key, delay = 350) => {
        await send({ type: "key", key });
        await sleep(delay);
      };
      const type = async (value, pace = 95) => {
        for (const [i, text] of [...value].entries()) {
          await send({ type: "text", text });
          await sleep(pace + [0, 14, -12, 6][i % 4]);
        }
      };
      const before = await state();
      assert.equal(before.activeTab, spaces[0].pages[0].key);
      await move(Math.round(width * (chrome.sidebarSide === "right" ? 0.16 : 0.84)), Math.round(height * 0.77));
      await sleep(450);
      await act({ ...ctx, before, active, state, key, type });
    },
  };
}

export async function warmTabs({ call, sleep }, ...tabs) {
  for (const tab of tabs) {
    await call("activate_tab", { tab });
    await sleep(650);
  }
}

export async function visit({ call, window, instance, sleep }, ...keys) {
  const { profile, activeTab } = await call("windows.get", { window });
  for (const key of keys) {
    const address = url(key);
    const { tab } = await call("new_tab", { window, url: address });
    try {
      const page = await instance.page(t => t.url === address && t.title.length > 0);
      page.close();
      await sleep(500);
      const { items } = await call("history.search", { profile, query: key });
      assert.ok(items.some(row => row.url === address), address);
    } finally {
      await call("close_tab", { tab });
    }
  }
  await call("activate_tab", { tab: activeTab });
}

export default commandScene({
  spaces: [travel, studio, research],
  chrome: CHROME_PRESETS.arcSidebar,
  poster: 4.5,
  clipAlt: "Over Madeira, the Command Bar finds History, calculates 12 × 7 and switches to the open Coastal Walks map.",
  async setup(ctx) {
    await warmTabs(ctx, "trails", "madeira");
  },
  async act({ key, type, sleep, before, state }) {
    await key("cmd-l", 300);
    await type("history", 76);
    await sleep(670);
    await key("cmd-a", 120);
    await type("12*7", 108);
    await key("down", 780);
    await key("cmd-a", 120);
    await type("coastal", 88);
    await sleep(970);
    await key("enter", 1070);
    const after = await state();
    assert.equal(after.activeTab, "trails");
    assert.equal(after.tabs, before.tabs);
  },
});
