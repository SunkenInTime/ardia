import assert from "node:assert/strict";
import { CHROME_PRESETS, product, engineering, research } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export default {
  spaces: [product, engineering, research].map(space => ({ ...space, icon: undefined })),
  chrome: CHROME_PRESETS.compactBar,
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  settings: { cliPrivateWindows: true, newTabOpens: "page", searchSuggestions: false },
  poster: 3.95,
  clipAlt: "A new Incognito window opens the Madeira travel guide in its own private tab.",
  async setup({ call, window, sleep, width, height }) {
    const incognito = await call("windows.create", { private: true, profile: product.id });
    assert.equal(incognito.kind, "private");
    assert.notEqual(incognito.id, window);
    await sleep(850);
    const { frame } = await call("windows.setFrame", { window, frame: [68, 46, 760, 530] });
    return { privateId: incognito.id, expectedSize: [width, height], width: frame[2], height: frame[3] };
  },
  async act({ call, privateId, sleep, width, height, expectedSize }) {
    const frames = async () => {
      const { windows } = await call("debug.windows");
      const row = windows.find(item => item.category === "private");
      assert.ok(row?.first_frame_drawn);
      return row.frame_count;
    };
    const send = async action => {
      const receipt = await call("input", { window: privateId, actions: [action] });
      assert.equal(receipt.window, privateId);
      assert.ok(receipt.queued > 0);
    };
    assert.deepEqual([width, height], expectedSize);
    assert.equal((await call("status")).windows, 2);
    const before = await frames();
    await sleep(760);
    await send({ type: "key", key: "cmd-l" });
    await sleep(490);
    for (const text of url("madeira")) {
      await send({ type: "text", text });
      await sleep(78);
    }
    await sleep(430);
    await send({ type: "key", key: "enter" });
    await sleep(1870);
    assert.ok(await frames() > before);
    const { items } = await call("history.search", { profile: product.id, query: "madeira" });
    assert.ok(!items.some(item => item.url === url("madeira")));
  },
};
