import { spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { BusyTargetError, DEFAULT_IDLE_HOURS, agentFolderRoots, formatGiB, lastUsedMs, measureBlocks, openPaths, withIdleTarget } from "./build-folders-lib.mjs";
import { freeBytesOn } from "./free-space.mjs";
import { warmPaths } from "./warm-main-lib.mjs";

const MIN_IDLE_HOURS = 3;
const WARM_CHECK = "agent-run-warm-check";
const WARM_CHECK_IDLE_HOURS = 24;
const HOUR_MS = 3_600_000;
const ASIDE = /^\.reclaiming-[0-9a-f]{8}-(.+)$/;
const SLOT = /^agent-run-(cargo-(?:build|check)-\d{1,2})$/;
const LOCKED = path.join(path.dirname(fileURLToPath(import.meta.url)), "locked");

export function idleHoursFrom(env = process.env, override = null) {
  const source = override === null ? "ARDIA_BUILD_FOLDER_IDLE_HOURS" : "--idle-hours";
  const text = String(override ?? env.ARDIA_BUILD_FOLDER_IDLE_HOURS ?? "").trim();
  if (text === "") return DEFAULT_IDLE_HOURS;
  if (Number(text) === 0 && override === null) return 0;
  if (!(Number(text) >= MIN_IDLE_HOURS)) throw new RangeError(`${source} takes ${MIN_IDLE_HOURS} hours or more, not ${JSON.stringify(text)}`);
  return Number(text);
}

export function disposableIdentity(dir) {
  try {
    const { dev, ino } = fs.lstatSync(dir);
    return fs.readFileSync(path.join(dir, ".ardia-disposable"), "utf8") === `${fs.realpathSync(dir)}\n${dev}:${ino}\n` ? { dev, ino } : null;
  } catch {
    return null;
  }
}

function sitsIn(file, folder) {
  const { dev, ino } = fs.statSync(folder);
  for (let at = fs.realpathSync(file); ; at = path.dirname(at)) {
    const stat = fs.statSync(at);
    if (stat.dev === dev && stat.ino === ino) return true;
    if (at === path.dirname(at)) return false;
  }
}

function overlapsWarmRoot(dir, env, home) {
  const { root } = warmPaths(env, home);
  return fs.existsSync(root) && (sitsIn(dir, root) || sitsIn(root, dir));
}

const recordOf = (aside) => `${aside}.json`;

export function moveAside(dir, { home = os.homedir(), env = process.env, usedBeforeMs, open = openPaths }) {
  const name = path.basename(dir);
  const managed = agentFolderRoots(home).some((root) => dir === path.join(root.dir, name) && root.accepts(name));
  if (!managed || !fs.lstatSync(dir).isDirectory()) throw new BusyTargetError("it isn't an agent build folder");
  withIdleTarget(
    dir,
    () => {
      const proven = disposableIdentity(dir);
      if (!proven) throw new BusyTargetError("no marker of our own tools shows that it can go");
      if (overlapsWarmRoot(dir, env, home)) throw new BusyTargetError("it overlaps the warm snapshots");
      if (lastUsedMs(dir) >= usedBeforeMs) throw new BusyTargetError("it was used after it was listed");
      const to = path.join(path.dirname(dir), `.reclaiming-${randomBytes(4).toString("hex")}-${name}`);
      fs.writeFileSync(recordOf(to), JSON.stringify({ from: dir, to, ...proven }), { flag: "wx" });
      try {
        const { dev, ino } = fs.lstatSync(dir);
        if (dev !== proven.dev || ino !== proven.ino) throw new BusyTargetError("another folder took its place while it was checked");
        fs.renameSync(dir, to);
      } catch (error) {
        fs.rmSync(recordOf(to), { force: true });
        throw error;
      }
    },
    { open },
  );
}

function moveInSlot(slot, dir, { home, env, usedBeforeMs }) {
  const script = `import { moveAside } from ${JSON.stringify(import.meta.url)}; try { moveAside(${JSON.stringify(dir)}, { usedBeforeMs: ${usedBeforeMs} }); } catch (error) { console.error(error.message); process.exitCode = 1; }`;
  const result = spawnSync(LOCKED, [slot, "--wait", "0", "--", process.execPath, "--input-type=module", "-e", script], { env: { ...process.env, ...env, HOME: home }, encoding: "utf8" });
  if (result.status !== 0) throw new BusyTargetError(result.status === 75 ? "its cargo slot is taken" : (result.stderr || "").trim());
}

export function movedByReclaim(aside) {
  try {
    const record = JSON.parse(fs.readFileSync(recordOf(aside), "utf8"));
    const { dev, ino } = fs.lstatSync(aside);
    return record.to === aside && record.from === originalOf(aside) && record.dev === dev && record.ino === ino;
  } catch {
    return false;
  }
}

const originalOf = (aside) => path.join(path.dirname(aside), ASIDE.exec(path.basename(aside))[1]);

function foldersIn(home, wanted, log) {
  return agentFolderRoots(home).flatMap((root) => {
    try {
      return fs
        .readdirSync(root.dir, { withFileTypes: true })
        .filter((entry) => entry.isDirectory() && wanted(entry.name, root))
        .map((entry) => path.join(root.dir, entry.name));
    } catch (error) {
      if (error.code !== "ENOENT") log(`build-folders: skipped ${root.dir}: ${error.message}`);
      return [];
    }
  });
}

function allocatedBytesOf(dir) {
  return Number.parseInt(spawnSync("du", ["-sk", dir], { encoding: "utf8" }).stdout, 10) * 1024;
}

export function capWarmCheck({ home = os.homedir(), env = process.env, now = Date.now, freeBytes = freeBytesOn, sizeOf = allocatedBytesOf, log = console.log, ...rest } = {}) {
  const dir = path.join(home, "ardia", "target", WARM_CHECK);
  if (!fs.existsSync(dir)) return null;
  const bytes = (name, fallback) => Number(env[name] || fallback) * 1024 ** 3;
  let why = null;
  if (now() - lastUsedMs(dir) >= WARM_CHECK_IDLE_HOURS * HOUR_MS) why = `unused for ${WARM_CHECK_IDLE_HOURS} h`;
  else if (freeBytes(dir) < bytes("ARDIA_WARM_CHECK_FREE_GB", 40)) why = `only ${formatGiB(freeBytes(dir))} is free`;
  else if (sizeOf(dir) > bytes("ARDIA_WARM_CHECK_MAX_GB", 15)) why = "it is over its size limit";
  if (!why) return null;
  log(`build-folders: deleting ${dir}, so the next check there starts cold: ${why}`);
  return reclaimFolders({ home, env, now, log, idleHours: 0, only: WARM_CHECK, ...rest });
}

export function reclaimFolders({ only = null, home = os.homedir(), env = process.env, idleHours = DEFAULT_IDLE_HOURS, now = Date.now, open = openPaths, measure = measureBlocks, log = console.log } = {}) {
  const kept = [];
  const keep = (dir, why) => kept.push({ path: dir, why }) && log(`build-folders: kept ${dir}: ${why}`);
  const options = { home, env, open, usedBeforeMs: now() - idleHours * HOUR_MS };
  for (const dir of foldersIn(home, (name, root) => root.accepts(name) && (!only || name === only), log)) {
    if (lastUsedMs(dir) >= options.usedBeforeMs) continue;
    const slot = SLOT.exec(path.basename(dir))?.[1];
    try {
      if (slot) moveInSlot(slot, dir, options);
      else moveAside(dir, options);
    } catch (error) {
      keep(dir, error.message);
    }
  }
  const asides = foldersIn(home, (name) => ASIDE.test(name) && (!only || ASIDE.exec(name)[1] === only), () => {});
  const sizes = asides.length ? measure(asides) : null;
  const removed = [];
  for (const aside of asides) {
    try {
      withIdleTarget(
        aside,
        () => {
          if (!movedByReclaim(aside)) throw new BusyTargetError("no record shows that a reclaim moved it here");
          if (overlapsWarmRoot(aside, env, home)) throw new BusyTargetError("it overlaps the warm snapshots");
          fs.rmSync(aside, { recursive: true, force: true, maxRetries: 3 });
        },
        { open },
      );
      fs.rmSync(recordOf(aside), { force: true });
      removed.push(originalOf(aside));
    } catch (error) {
      keep(aside, error.message);
    }
  }
  if (removed.length) {
    const size = sizes && removed.length === asides.length ? `: ${formatGiB(sizes.together.unique)} freed (${formatGiB(sizes.together.allocated)} by du; the rest is shared with folders that stay)` : "";
    log(`build-folders: removed ${removed.length} idle build folder(s)${size}: ${removed.join(", ")}`);
  }
  return { removed, kept };
}
