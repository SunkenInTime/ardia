import assert from "node:assert/strict";
import { CHROME_PRESETS, music, product, kitchen } from "../workspaces.mjs";

export async function settingsFrame(call) {
  const { windows } = await call("debug.windows");
  const pane = windows.find(row => row.category === "settings");
  assert.ok(pane?.first_frame_drawn, "Settings did not draw");
  return pane.frame_count;
}

export function settingsScene({ pane, setup, act, spaces, ...options }) {
  return {
    spaces: spaces.map(space => ({ ...space, icon: undefined })),
    captureWindow: "settings",
    tileCheck: "skip",
    durationMin: 4,
    durationMax: 7,
    ...options,
    async setup(ctx) {
      const state = await setup?.(ctx);
      const { opened } = await ctx.call("open_url", { url: "ardia://settings/" + pane });
      assert.equal(opened, true);
      return state;
    },
    async act(ctx) {
      const { call, input, move, click, sleep, window, width, height } = ctx;
      assert.equal(window, "settings");
      const first = await settingsFrame(call);
      const send = async action => {
        const receipt = await input(action);
        assert.equal(receipt.window, window);
        assert.ok(receipt.queued > 0);
      };
      const key = key => send({ type: "key", key });
      const type = async (value, delay = 80) => {
        for (const text of value) {
          await send({ type: "text", text });
          await sleep(delay);
        }
      };
      const search = async value => {
        await click(94, 65);
        await sleep(210);
        await type(value);
        await sleep(520);
        await key("enter");
        await sleep(760);
      };
      await move(width - 145, Math.round(height * 0.67));
      await sleep(380);
      await act({ ...ctx, key, type, search });
      assert.ok(await settingsFrame(call) > first, "Settings did not redraw after input");
    },
  };
}

export default settingsScene({
  spaces: [music, product, kitchen],
  chrome: CHROME_PRESETS.softGlow,
  pane: "shortcuts",
  poster: 4.15,
  clipAlt: "A search for Command–Shift–T reveals Reopen Closed Tab and its shortcut editor.",
  async act({ call, search, click, width, sleep, key }) {
    const before = await call("settings.get", { keys: ["shortcuts"] });
    await search("cmd shift t");
    await click(width - 100, 355);
    await sleep(1270);
    await key("escape");
    await sleep(650);
    assert.deepEqual(await call("settings.get", { keys: ["shortcuts"] }), before);
  },
});
