import { spawnSync } from "node:child_process";
import { existsSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";

const DAEMON = "fileproviderd";
const STEP_SECONDS = 5;
const STILL_SHARE = 0.04;
const DISTURBED_SECONDS = 5;

export const cpuSeconds = (time) => time.split(/[-:]/).reverse().reduce((sum, part, i) => sum + Number(part) * [1, 60, 3600, 86400][i], 0);

export function readings(ps) {
  const rows = ps.split("\n").map((line) => line.trim().match(/^(\d+)\s+(\S+)\s+(.+)$/)).filter((row) => row?.[3].split("/").at(-1) === DAEMON);
  return Object.fromEntries(rows.map(([, pid, time]) => [pid, cpuSeconds(time)]));
}

export const used = (before, after) => Object.entries(after).reduce((sum, [pid, seconds]) => sum + seconds - (before[pid] ?? 0), 0);

export async function waitUntilStill({ sample, pause, still, max }) {
  if (still === 0) return { still: null, waited: 0, last: sample() };
  let last = sample(), calm = 0, waited = 0;
  while (last && Object.keys(last).length && calm < still && waited < max) {
    await pause(STEP_SECONDS);
    waited += STEP_SECONDS;
    const next = sample();
    calm = next && used(last, next) <= STEP_SECONDS * STILL_SHARE ? calm + STEP_SECONDS : 0;
    last = next;
  }
  return { still: !!last && (!Object.keys(last).length || calm >= still), waited, last };
}

export function waitText({ still, waited, last }, max) {
  if (still === null) return `${DAEMON} wasn't waited for (GATE_STILL_SECONDS=0)`;
  if (!last) return `couldn't read ${DAEMON}'s processor time after ${waited} s, so this round may be disturbed`;
  if (!still) return `${DAEMON} was still busy after ${max} s, so this round may be disturbed`;
  return `waited ${waited} s until ${DAEMON} was still`;
}

export function roundText(before, after) {
  if (!before || !after) return `can't say whether it was disturbed: ${DAEMON}'s processor time couldn't be read`;
  const seconds = used(before, after);
  return seconds > DISTURBED_SECONDS ? `DISTURBED: ${DAEMON} used ${Math.round(seconds)} s of processor time during it` : null;
}

function sample() {
  const ps = spawnSync("ps", ["-Ao", "pid=,time=,comm="], { encoding: "utf8" });
  return ps.status === 0 ? readings(ps.stdout) : null;
}

async function main([mode, file]) {
  if (mode === "wait") {
    const max = Number(process.env.GATE_STILL_WAIT ?? 600);
    const result = await waitUntilStill({ sample, pause: (seconds) => sleep(seconds * 1000), still: Number(process.env.GATE_STILL_SECONDS ?? 60), max });
    writeFileSync(file, JSON.stringify(result.last));
    console.log(waitText(result, max));
  } else if (mode === "round") {
    const said = roundText(JSON.parse(readFileSync(file, "utf8")), sample());
    if (said) console.log(said);
  } else {
    console.error("usage: quiet-mac.mjs wait|round <file>");
    process.exitCode = 64;
  }
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) await main(process.argv.slice(2));
