import assert from "node:assert/strict";
import { CHROME_PRESETS, editorial, travel, studio } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { commandScene } from "./command-bar.mjs";

export async function waitForPage({ instance, sleep }, key) {
  const page = await instance.page(target => target.url === url(key) && target.title?.length > 0);
  try {
    const deadline = Date.now() + 8000;
    const ready = "document.readyState === 'complete' && document.body?.innerText.length > 0 && document.fonts.check('16px Allo')";
    while (!(await page.eval(ready))) {
      assert.ok(Date.now() < deadline, `Page did not render: ${key}`);
      await sleep(80);
    }
    await sleep(250);
  } finally {
    page.close();
  }
}

export default commandScene({
  spaces: [editorial, travel, studio],
  chrome: CHROME_PRESETS.arcSidebar,
  poster: 3.15,
  clipAlt: "Command and Return open Tea House Guide in a new tab and keep Kyoto Journal in the sidebar.",
  async setup({ instance }) {
    return { instance };
  },
  async act(ctx) {
    const { key, type, sleep, call, before, state, active, cut } = ctx;
    await key("cmd-l", 470);
    await type(url("teahouse"), 87);
    await sleep(940);
    await cut(async () => {
      await key("cmd-enter", 100);
      await waitForPage(ctx, "teahouse");
    });
    await sleep(1460);
    assert.equal((await state()).tabs, before.tabs + 1);
    assert.equal((await active()).url, url("teahouse"));
    assert.equal((await call("tabs.get", { tab: before.activeTab })).url, url("kyoto"));
  },
});
