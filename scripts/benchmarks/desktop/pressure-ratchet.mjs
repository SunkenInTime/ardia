import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { pairedVerdict } from "../perf-ratchet.mjs";
import { coldProfileId, SWIPE_FORWARD_DX, SWIPE_SETTLE_MS } from "./cold-profiles.mjs";
import { gpuiOps } from "./gpui-driver.mjs";
import { median } from "./median.mjs";

const count = 5;
export const typingText = "abcdefghijklmnopqrst";
const keyCounts = { commandBar: 1, typing: typingText.length, newTab: 1, collapse: 1, expand: 1 };
const phases = ["hover", "sidebar", "switch", "resize", "coldSwipe", "warmSwipe", ...Object.keys(keyCounts)];

export function swipeSeed(tabCount) {
  const profiles = Array.from({ length: count }, (_, i) => ({ id: coldProfileId(i), name: `Profile ${i + 1}` }));
  const tabs = Array.from({ length: tabCount }, (_, i) => ({
    id: "t" + i, title: "Reading list " + (i + 1), url: "about:blank#" + i, profileId: profiles[i % count].id,
  }));
  const live = { version: 2, folderOrder: [], folders: {}, items: {}, accounts: {} };
  for (const { id: profileId } of profiles) {
    const id = "folder-" + profileId;
    live.folderOrder.push(id);
    live.folders[id] = { id, profileId, kind: "documents", name: "Reading", sources: ["notion"] };
    live.items[id] = Array.from({ length: 12 }, (_, i) => ({
      id: `${id}-${i}`, source: "notion", title: `Document ${i}`, url: `https://example.invalid/${id}/${i}`,
    }));
  }
  return { profiles, tabs, live };
}

export async function swipeLaps(ctl, phase, wait = sleep) {
  if (await gpuiOps.windowProfile(ctl) !== coldProfileId(0)) throw Error("wrong initial swipe profile");
  for (const forward of [true, false]) {
    await phase(forward ? "coldSwipe" : "warmSwipe", count - 1, 0, async i => {
      await gpuiOps.swipeSidebar(ctl, forward ? SWIPE_FORWARD_DX : -SWIPE_FORWARD_DX);
      await wait(SWIPE_SETTLE_MS);
      const expected = coldProfileId(forward ? i + 1 : count - 2 - i);
      if (await gpuiOps.windowProfile(ctl) !== expected) throw Error(`swipe did not land on ${expected}`);
    });
  }
}

export function switchTimes(data) {
  const dir = join(data, "Telemetry", "local");
  const values = [];
  for (const file of readdirSync(dir).filter(f => f.endsWith(".jsonl"))) {
    for (const line of readFileSync(join(dir, file), "utf8").split("\n")) {
      if (!line.includes('"profile_switched"')) continue;
      const { kind, sent, event, properties: local } = JSON.parse(line);
      if (kind !== "event" || sent !== false || event !== "profile_switched") continue;
      if (local.profiles === count) values.push(local.switch_ms);
    }
  }
  return values;
}

function measurements({ phases: results, switches }) {
  if (switches.length !== 2 * (count - 1) || !switches.every(x => Number.isSafeInteger(x) && x >= 0)) {
    throw Error("incomplete profile switch timings");
  }
  const values = { "swipe.switchMedianMs": median(switches), "swipe.switchMaxMs": Math.max(...switches) };
  for (const name of phases) {
    const { drawMs, submitMs, missed120HzSlots, inputToSubmitMs } = results[name] ?? {};
    if (!Number.isSafeInteger(drawMs?.n) || drawMs.n < 1 || drawMs.n !== submitMs?.n ||
        ![drawMs.p95, submitMs.p95].every(x => Number.isFinite(x) && x >= 0) ||
        !Number.isSafeInteger(missed120HzSlots) || missed120HzSlots < 0) throw Error(`incomplete ${name} trace`);
    if (Object.hasOwn(keyCounts, name)) {
      if (inputToSubmitMs?.n !== keyCounts[name] || !Number.isFinite(inputToSubmitMs.p95) || inputToSubmitMs.p95 < 0) {
        throw Error(`incomplete ${name} input latency: expected ${keyCounts[name]} samples, got ${inputToSubmitMs?.n ?? 0}`);
      }
      values[name + ".inputP95Ms"] = inputToSubmitMs.p95;
    }
    values[name + ".drawP95Ms"] = drawMs.p95;
    values[name + ".submitP95Ms"] = submitMs.p95;
    values[name + ".missed120HzSlots"] = missed120HzSlots;
  }
  return values;
}

export function pressureVerdict(arms, rounds) {
  if (arms.length !== 2 || rounds.length < 2) throw Error("pressure ratchet needs two arms and at least two rounds");
  const [control, candidate] = arms.map((app, side) => rounds.map((pair, i) => {
    const trial = pair[(side + i) % 2];
    if (pair.length !== 2 || trial?.app !== app) throw Error(`invalid pressure pair in round ${i + 1}`);
    return measurements(trial);
  }));
  const ceilings = Object.fromEntries(Object.keys(control[0]).map(key => [key, 0]));
  return pairedVerdict(arms, control, candidate, ceilings);
}
