import assert from "node:assert/strict";
import { CHROME_PRESETS, product, music, editorial } from "../workspaces.mjs";
import { url } from "../seed.mjs";

const badges = { showUnreadCounts: true, showTopAppBadges: true };

export default {
  spaces: [product, music, editorial],
  chrome: CHROME_PRESETS.borderless,
  settings: { showTabHoverMenu: false },
  tileCheck: "skip",
  minMotion: 0.05,
  durationMin: 4,
  durationMax: 7,
  poster: 2.75,
  clipAlt: "Unread counts arrive on the Inbox tile and Feedback inbox row while the Q4 roadmap stays open.",
  async setup({ call, instance, sleep }) {
    const { values } = await call("settings.set", { values: badges });
    assert.deepEqual(values, badges);
    for (const tab of ["inbox", "feedback", "roadmap"]) {
      await call("activate_tab", { tab });
      await sleep(720);
    }
    return { instance };
  },
  async act({ call, window, instance, move, sleep, sidebar }) {
    const setTitle = async (tab, title) => {
      const page = await instance.page(url(tab));
      try {
        await page.eval("document.title = " + JSON.stringify(title));
      } finally {
        page.close();
      }
      await sleep(520);
      assert.equal((await call("tabs.get", { tab })).title, title);
    };
    await move(sidebar + 184, 329);
    await sleep(520);
    await setTitle("inbox", "(3) Inbox");
    await move(43, 131, 610);
    await setTitle("feedback", "(7) Feedback inbox");
    await move(sidebar - 42, 154, 530);
    await sleep(730);
    await setTitle("inbox", "(4) Inbox");
    await move(sidebar + 143, 310, 630);
    await sleep(740);
    assert.equal((await call("windows.get", { window })).activeTab, "roadmap");
    assert.deepEqual(await call("settings.get", { keys: ["showUnreadCounts", "showTopAppBadges"] }), badges);
  },
};
