import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, studio, kitchen } from "../workspaces.mjs";
import { url } from "../seed.mjs";

const tab = "madeira";

export default {
  spaces: [{ ...travel, pages: travel.pages.filter(page => page.key !== "trails") }, studio, kitchen],
  chrome: CHROME_PRESETS.softGlow,
  settings: { mouseGestures: true },
  durationMin: 4,
  durationMax: 7,
  poster: 2.3,
  clipAlt: "A right-button drag left returns from Coastal Walks to Madeira. Drawing right brings the map back.",
  async setup({ call, instance, sleep }) {
    await call("tabs.navigate", { tab, url: url("trails") });
    const page = await instance.page(t => t.url === url("trails") && t.title === "Coastal Walks");
    page.close();
    await sleep(450);
    assert.equal((await call("tabs.get", { tab })).canGoBack, true);
    assert.equal((await call("status")).mouseGesture.enabled, true);
  },
  async act({ call, input, events, move, sleep, sidebar, width, height }) {
    const center = Math.round((width + sidebar) / 2);
    const y = Math.round(height * 0.53);
    const right = async (type, x) => {
      events.push({ x, y, at: Date.now() });
      await input({ type, x, y, button: "right", native: true });
    };
    await move(center + 118, y);
    await sleep(540);
    for (const [sign, command, page] of [[1, "back", "madeira"], [-1, "forward", "trails"]]) {
      await right("down", center + sign * 118);
      await sleep(140);
      for (let i = 1; i <= 32; i++) {
        await right("drag", center + Math.round(sign * 118 * Math.cos(Math.PI * i / 32)));
        await sleep(17);
      }
      await sleep(110);
      await right("up", center - sign * 118);
      await sleep(1080);
      assert.equal((await call("status")).mouseGesture.outcome, command);
      assert.equal((await call("tabs.get", { tab })).url, url(page));
    }
    await move(center + 174, y + 133, 440);
    await sleep(440);
  },
};
