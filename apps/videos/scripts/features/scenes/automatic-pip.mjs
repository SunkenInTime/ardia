import assert from "node:assert/strict";
import { CHROME_PRESETS, product, engineering, research } from "../workspaces.mjs";

export async function openPane(call, pane) {
  const result = await call("open_url", { url: "ardia://settings/" + pane });
  assert.equal(result.opened, true);
}

export async function changeSettings(call, values) {
  await call("settings.set", { values });
  assert.deepEqual(await call("settings.get", { keys: Object.keys(values) }), values);
}

export function settingsScene({ pane = "tabs", ...scene }) {
  return {
    captureWindow: "settings",
    tileCheck: "skip",
    durationMin: 4,
    durationMax: 7,
    ...scene,
    async setup({ call, sleep }) {
      await openPane(call, pane);
      await sleep(700);
      const { windows } = await call("debug.windows");
      assert.ok(windows.some(row => row.category === "settings" && row.first_frame_drawn));
      assert.deepEqual(await call("settings.get", { keys: Object.keys(scene.settings) }), scene.settings);
    },
  };
}

export default settingsScene({
  spaces: [product, engineering, research],
  chrome: CHROME_PRESETS.compactBar,
  settings: { autoPictureInPicture: false },
  poster: 3.5,
  clipAlt: "The Media pane opens in Tabs settings and Automatic Picture in Picture switches on.",
  async act({ call, move, sleep, width, height }) {
    await move(width - 240, height - 190);
    await sleep(480);
    await move(338, 140, 660);
    await openPane(call, "media");
    await sleep(920);
    await move(width - 53, 106, 710);
    await sleep(240);
    await changeSettings(call, { autoPictureInPicture: true });
    await sleep(820);
    await move(width - 240, height - 190, 610);
    await sleep(540);
  },
});
