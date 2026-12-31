import assert from "node:assert/strict";
import { CHROME_PRESETS, research, engineering, music } from "../workspaces.mjs";

const tabs = ["field", "specimens", "moss"];

export default {
  spaces: [{ ...research, pages: [...research.pages.slice(1), research.pages[0]] }, engineering, music],
  chrome: CHROME_PRESETS.borderless,
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 2.45,
  clipAlt: "Moss Survey leaves a three-page split, then Field Journal and Specimen Index return to individual sidebar rows.",
  async setup({ call, sleep }) {
    const split = await call("splits.create", { tabs });
    assert.deepEqual(split.tabs, tabs);
    await sleep(1000);
  },
  async act({ call, move, sleep, width, sidebar }) {
    await move(width - 215, 310);
    await sleep(710);
    await move(width - 38, 44, 550);
    await call("splits.removeTab", { tab: "moss" });
    await sleep(1020);
    const [pair] = await call("splits.list");
    assert.deepEqual(pair?.tabs, ["field", "specimens"]);
    await move(Math.round((width + sidebar) / 2) - 38, 44, 740);
    await sleep(300);
    await call("splits.separate", { split: pair.id });
    await sleep(900);
    assert.deepEqual(await call("splits.list"), []);
    for (const tab of tabs) assert.equal((await call("tabs.get", { tab })).split, null);
    await move(sidebar + 155, 275, 670);
    await sleep(750);
  },
};
