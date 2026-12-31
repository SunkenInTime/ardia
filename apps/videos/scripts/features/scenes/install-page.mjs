import assert from "node:assert/strict";
import { CHROME_PRESETS, music, travel, product } from "../workspaces.mjs";

export function findCommand({ spaces, chrome, title, command, setup, clipAlt }) {
  return {
    spaces: spaces.map(space => ({ ...space, icon: undefined })),
    chrome,
    settings: { commandBarPlacement: "centred", searchSuggestions: false },
    durationMin: 4,
    durationMax: 7,
    poster: 3.25,
    clipAlt,
    async setup(ctx) {
      const catalog = await ctx.call("menus.bar");
      const contains = items => items.some(item => item.command === command || (item.submenu && contains(item.submenu)));
      assert.ok(contains(catalog), title);
      await setup?.(ctx);
    },
    async act({ call, input, move, sleep, width, height, window }) {
      const before = await call("status");
      const center = Math.round((width + (chrome.sidebarSide === "right" ? -1 : 1) * chrome.sidebarWidth) / 2);
      await move(center + 284, height - 208);
      await sleep(540);
      await input({ type: "key", key: "cmd-l" });
      await sleep(410);
      for (const text of title.replace("…", "").toLowerCase()) {
        const receipt = await input({ type: "text", text });
        assert.equal(receipt.window, window);
        await sleep(85);
      }
      await move(center + 123, Math.round(height * 0.43), 640);
      await sleep(1280);
      await input({ type: "key", key: "escape" });
      await sleep(880);
      const after = await call("status");
      assert.equal(before.activeTab, spaces[0].pages[0].key);
      assert.equal(after.activeTab, before.activeTab);
      assert.equal(after.windows, before.windows);
    },
  };
}

export default findCommand({
  spaces: [music, travel, product],
  chrome: CHROME_PRESETS.arcSidebar,
  command: "installPageAsApp",
  title: "Install Page as App…",
  clipAlt: "The Command Bar finds Install Page as App over the Liner Notes website.",
});
