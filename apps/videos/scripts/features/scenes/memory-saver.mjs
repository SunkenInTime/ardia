import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, kitchen, studio } from "../workspaces.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";

export async function updateSetting(call, values) {
  const result = await call("settings.set", { values });
  assert.deepEqual(result.values, values);
  assert.deepEqual(await call("settings.get", { keys: Object.keys(values) }), values);
}

export default settingsScene({
  spaces: [engineering, kitchen, studio],
  chrome: CHROME_PRESETS.topToolbar,
  pane: "advanced",
  settings: { memorySaver: false },
  poster: 4.35,
  clipAlt: "Settings finds Memory Saver and switches from Off to Balanced, making the sleep interval available.",
  async act({ call, search, sleep }) {
    await search("memory saver");
    assert.equal((await call("settings.get", { keys: ["memorySaver"] })).memorySaver, false);
    await updateSetting(call, { memorySaver: true, memorySaverMode: "balanced", loadProfilesWhenOpened: true, unloadProfilesAfter: "15m" });
    await sleep(1750);
  },
});
