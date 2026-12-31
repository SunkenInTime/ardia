import assert from "node:assert/strict";
import { CHROME_PRESETS, product, engineering, editorial } from "../workspaces.mjs";
import { indigoVelvet } from "../themes.mjs";
import { url } from "../seed.mjs";
import { applyTabs } from "./top-apps.mjs";

export default {
  spaces: [{ ...product, theme: indigoVelvet, tiles: product.tiles.slice(1) }, engineering, editorial],
  chrome: CHROME_PRESETS.topToolbar,
  durationMin: 4,
  durationMax: 7,
  poster: 3.6,
  clipAlt: "Two copies of Inbox open in the Work and Personal containers, each with its own colored tab indicator.",
  async setup({ call, window, sleep }) {
    const { containers } = await call("profiles.containers", { profile: product.id });
    const work = containers.find(c => c.name === "Work");
    const personal = containers.find(c => c.name === "Personal");
    assert.ok(work && personal && work.id !== personal.id);
    await applyTabs(call, { op: "open", window, urls: [url("inbox")], container: work.id, activate: true });
    await sleep(800);
    return { work, personal };
  },
  async act({ call, window, move, sleep, work, personal, sidebar }) {
    const first = (await call("windows.get", { window })).activeTab;
    assert.equal((await call("tabs.get", { tab: first })).container, work.id);
    await move(sidebar + 177, 300);
    await sleep(690);
    await move(99, 302, 650);
    await applyTabs(call, { op: "open", window, urls: [url("inbox")], container: personal.id, activate: true });
    await sleep(1100);
    const second = (await call("windows.get", { window })).activeTab;
    assert.notEqual(second, first);
    const copy = await call("tabs.get", { tab: second });
    assert.equal(copy.container, personal.id);
    assert.equal(copy.url, url("inbox"));
    await move(sidebar + 130, 390, 550);
    await call("splits.create", { tabs: [first, second] });
    await sleep(1450);
    assert.deepEqual((await call("splits.list", { window }))[0]?.tabs, [first, second]);
    assert.equal((await call("tabs.get", { tab: first })).container, work.id);
    await move(640, 380, 580);
    await sleep(370);
  },
};
