import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, studio, research } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { settingsScene } from "./keyboard-shortcuts.mjs";

export async function showRouting({ input, sleep }) {
  const { queued } = await input(...["began", "changed", "ended"].map(phase => ({
    type: "scroll", x: 520, y: 360, dy: phase === "ended" ? 0 : -600, dx: 0, phase,
  })));
  assert.equal(queued, 3);
  await sleep(860);
}

const atlas = new URL("atlas", url("field")).href;

export default settingsScene({
  spaces: [travel, studio, research],
  chrome: CHROME_PRESETS.arcSidebar,
  pane: "automations",
  poster: 3.35,
  clipAlt: "A broad link rule moves below a site rule so the field atlas opens in Research.",
  async setup({ call }) {
    const broad = await call("airTraffic.addRule", { when: { kind: "contains", text: "example" }, profile: studio.id });
    const field = await call("airTraffic.addRule", { when: { kind: "site", host: "field.example" }, profile: research.id });
    await call("airTraffic.addRule", { when: { kind: "site", host: "trails.example" }, profile: travel.id });
    assert.equal((await call("airTraffic.test", { url: atlas })).profileName, studio.name);
    return { broad: broad.id, field: field.id };
  },
  async act(ctx) {
    const { call, move, sleep, broad, field, height } = ctx;
    await showRouting(ctx);
    await move(520, height - 455, 580);
    await sleep(460);
    await move(520, height - 405, 740);
    const order = await call("airTraffic.moveRule", { id: broad, index: 1 });
    assert.deepEqual(order.slice(0, 2), [field, broad]);
    await sleep(900);
    assert.equal((await call("airTraffic.test", { url: atlas })).profileName, research.name);
    await move(640, height - 210, 540);
    await sleep(620);
  },
});
