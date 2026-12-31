import assert from "node:assert/strict";
import { join } from "node:path";
import { CHROME_PRESETS, product, studio, travel } from "../workspaces.mjs";
import { indigoVelvet } from "../themes.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";

export const turnOnPoint = (width, height) => [width - 68, height - 75];

export async function scratchSync({ call, instance }) {
  assert.ok(instance.alive);
  assert.match(instance.data, /\/run-[\w-]+\/d-[\w-]+$/);
  const state = await call("sync.status");
  assert.equal(state.status, "off");
  assert.equal(state.enabled, false);
  assert.equal(state.folder, null);
  assert.equal(state.devices.length, 0);
  return { folder: join(instance.data, "Ardia Sync") };
}

export async function waitForSync({ call, sleep, folder }) {
  const deadline = Date.now() + 3500;
  for (;;) {
    const state = await call("sync.status");
    if (state.enabled) {
      assert.equal(state.folder, folder);
      assert.ok(state.devices.every(device => device.current));
      if (state.status === "updated" || state.status === "updating") return state;
    }
    assert.ok(Date.now() < deadline, "Scratch Sync did not start");
    await sleep(80);
  }
}

export async function startScratchSync(ctx) {
  const { call, sleep, window } = ctx;
  const { folder } = await scratchSync(ctx);
  const { profile } = await call("windows.get", { window });
  const send = async action => {
    const receipt = await call("input", { window: "settings", actions: [action] });
    assert.equal(receipt.window, "settings");
    assert.ok(receipt.queued > 0);
  };
  assert.ok((await call("open_url", { url: "ardia://settings/general" })).opened);
  await sleep(850);
  const { windows } = await call("debug.windows");
  assert.ok(windows.some(row => row.category === "settings" && row.first_frame_drawn));
  await send({ type: "click", x: 94, y: 65 });
  await sleep(180);
  await send({ type: "text", text: "Sync" });
  await sleep(500);
  await send({ type: "key", key: "enter" });
  await sleep(650);
  const [x, y] = turnOnPoint(900, 660);
  await send({ type: "click", x, y });
  await waitForSync({ call, sleep, folder });
  await sleep(450);
  await send({ type: "key", key: "escape" });
  await sleep(350);
  const state = await call("sync.now");
  assert.ok(state.profiles[profile]?.enabled);
  assert.equal(state.types.tabs, true);
  return { folder, profile };
}

export const syncSettings = { language: "en", interfaceScale: 1 };

export default settingsScene({
  spaces: [{ ...product, theme: indigoVelvet }, studio, travel],
  chrome: CHROME_PRESETS.compactBar,
  settings: syncSettings,
  pane: "general",
  poster: 3.6,
  clipAlt: "Searching General settings for Sync reveals the end-to-end encryption message and the Turn On button.",
  setup: scratchSync,
  async act({ call, search, move, sleep, width, height }) {
    await search("Sync");
    await move(...turnOnPoint(width, height), 740);
    await sleep(1380);
    const state = await call("sync.status");
    assert.equal(state.enabled, false);
    assert.equal(state.folder, null);
  },
});
