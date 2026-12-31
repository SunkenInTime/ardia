import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, studio, editorial } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export default {
  spaces: [engineering, studio, editorial],
  chrome: CHROME_PRESETS.compactBar,
  settings: { afterClosingTab: "previouslyActive", showTabHoverMenu: false },
  tileCheck: "skip",
  poster: 3.9,
  clipAlt: "System Architecture closes, then reopens beside Core API Docs in its original position.",
  async setup({ call, sleep }) {
    await call("activate_tab", { tab: "systems" });
    await sleep(900);
  },
  async act({ call, input, window, move, sleep, sidebar }) {
    const pages = async () => (await call("tabs.list", { window, profile: engineering.id })).map(tab => tab.url);
    const before = await pages();
    await move(sidebar + 151, 400);
    await sleep(550);
    await move(98, 283, 670);
    await input({ type: "key", key: "cmd-w" });
    await move(sidebar + 92, 381, 530);
    await sleep(900);
    assert.ok(!(await pages()).includes(url("systems")));
    await input({ type: "key", key: "cmd-shift-t" });
    await sleep(1090);
    assert.deepEqual(await pages(), before);
    const tab = (await call("windows.get", { window })).activeTab;
    assert.equal((await call("tabs.get", { tab })).url, url("systems"));
    await sleep(1050);
  },
};
