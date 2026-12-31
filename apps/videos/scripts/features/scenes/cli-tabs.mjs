import assert from "node:assert/strict";
import { CHROME_PRESETS, research, editorial, travel } from "../workspaces.mjs";

export async function apply(call, ...ops) {
  const result = await call("apply", { ops });
  assert.equal(result.ok, true, JSON.stringify(result.error));
  assert.equal(result.applied, ops.length);
  return result.results;
}

export default {
  spaces: [research, editorial, travel],
  chrome: CHROME_PRESETS.arcSidebar,
  durationMin: 4,
  durationMax: 7,
  poster: 3.75,
  minMotion: 0.5,
  clipAlt: "Terminal commands group the Field Journal and Specimen Index, move Moss Survey into the group and pin it as a row.",
  async act({ call, move, sidebar, sleep }) {
    await move(sidebar + 146, 384);
    await sleep(540);
    await move(108, 345, 520);
    const [{ group }] = await apply(call, { op: "group.create", tabs: ["field", "specimens"], name: "Fieldwork", color: "green" });
    assert.ok(group);
    await sleep(960);
    await move(114, 440, 550);
    await apply(call, { op: "tab.move", tabs: ["moss"], group });
    assert.equal((await call("tabs.get", { tab: "moss" })).group, group);
    await sleep(850);
    await move(105, 298, 480);
    await apply(call, { op: "tab.pin", tabs: ["moss"], as: "row" });
    assert.equal((await call("tabs.get", { tab: "moss" })).pinned, "row");
    assert.equal((await call("status")).activeTab, "herbarium");
    await sleep(1150);
  },
};
