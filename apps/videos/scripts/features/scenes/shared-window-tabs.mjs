import assert from "node:assert/strict";
import { CHROME_PRESETS, music, studio, kitchen } from "../workspaces.mjs";
import { url } from "../seed.mjs";

export default {
  spaces: [music, studio, kitchen],
  chrome: CHROME_PRESETS.rightSidebar,
  settings: { shareTabsAcrossWindows: true, showTabHoverMenu: false },
  durationMin: 4,
  durationMax: 7,
  poster: 4.15,
  clipAlt: "Kyoto Journal opens in another Music window and appears in this sidebar, ready to read.",
  async act({ call, move, sleep, width, sidebar, window }) {
    const profile = music.id;
    const find = async () => (await call("tabs.list", { window, profile })).find(t => t.url === url("kyoto"));
    assert.equal(await find(), undefined);
    await move(width - sidebar - 140, 350);
    await sleep(540);
    const other = await call("windows.create", { profile, url: url("print") });
    assert.notEqual(other.id, window);
    await sleep(930);
    await move(width - sidebar / 2, 481, 590);
    const { tab } = await call("new_tab", { window: other.id, url: url("kyoto") });
    await sleep(1040);
    const mirrored = await find();
    assert.ok(mirrored);
    assert.notEqual(mirrored.id, tab);
    assert.equal((await call("tabs.get", { tab })).window, other.id);
    await call("activate_tab", { tab: mirrored.id });
    await move(width - sidebar - 221, 291, 740);
    await sleep(1380);
    const { activeTab } = await call("windows.get", { window });
    assert.equal((await call("tabs.get", { tab: activeTab })).url, mirrored.url);
  },
};
