import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

export const KEEP_HOURS = 2;
const HOUR_MS = 3_600_000;
const SLOT = /^agent-run-(cargo-(?:build|check)-\d{1,2})$/;
const HASH = /^[0-9a-f]{16}$/;
const TRIPLE = /^(?:aarch64|arm64|arm64e|armv7|i686|wasm32|x86_64)-(?:apple|linux|pc|unknown)-[a-z0-9_-]+$/;

const isFolder = (file) => Boolean(fs.lstatSync(file, { throwIfNoEntry: false })?.isDirectory());
const foldersIn = (dir) => (isFolder(dir) ? fs.readdirSync(dir).filter((name) => isFolder(path.join(dir, name))) : []);

export function slotOf(target, home = os.homedir()) {
  if (!target || !home || !isFolder(target)) return null;
  const real = fs.realpathSync(target);
  const slot = SLOT.exec(path.basename(real))?.[1];
  return slot && real === path.join(fs.realpathSync(home), "ardia", "target", path.basename(real)) ? { slot, dir: real } : null;
}

export function ownCrates(repo) {
  const listed = spawnSync("git", ["-C", repo, "ls-files", "-z", "--", "Cargo.toml", "*/Cargo.toml"], { encoding: "utf8", maxBuffer: 1 << 26 });
  const names = (listed.stdout ?? "").split("\0").filter(Boolean).map((file) => {
    const manifest = path.join(repo, file);
    const text = fs.existsSync(manifest) ? fs.readFileSync(manifest, "utf8") : "";
    return /^\[package\][^[]*?^name\s*=\s*"([^"]+)"/m.exec(text)?.[1];
  });
  return new Set(names.filter(Boolean));
}

function versionAt(dir) {
  const prints = path.join(dir, "fingerprint");
  if (!isFolder(prints)) return null;
  const names = fs.readdirSync(prints);
  const kinds = names.filter((name) => names.includes(`${name}.json`));
  if (kinds.length !== 1) return null;
  return { dir, kind: kinds[0], usedMs: Math.max(...names.map((name) => fs.lstatSync(path.join(prints, name)).mtimeMs)) };
}

function buildFolders(slot) {
  const profiles = foldersIn(slot).map((name) => path.join(slot, name));
  const crossProfiles = profiles.filter((dir) => TRIPLE.test(path.basename(dir))).flatMap((dir) => foldersIn(dir).map((name) => path.join(dir, name)));
  return [...profiles, ...crossProfiles].map((dir) => path.join(dir, "build")).filter(isFolder);
}

export function oldVersions(target, { own, home = os.homedir(), now = Date.now(), keepHours = KEEP_HOURS }) {
  const known = slotOf(target, home);
  if (!known) throw new RangeError(`${target || "an empty path"} isn't a build slot's folder`);
  const old = [];
  for (const build of buildFolders(known.dir)) {
    for (const crate of foldersIn(build).filter((name) => own.has(name))) {
      const kinds = Map.groupBy(
        foldersIn(path.join(build, crate)).filter((name) => HASH.test(name)).map((name) => versionAt(path.join(build, crate, name))).filter(Boolean),
        (version) => version.kind,
      );
      for (const versions of kinds.values()) {
        const [, ...older] = versions.sort((a, b) => b.usedMs - a.usedMs);
        old.push(...older.filter((version) => now - version.usedMs > keepHours * HOUR_MS).map((version) => ({ ...version, crate })));
      }
    }
  }
  return old;
}

export function mayPruneVersions(target, { home = os.homedir(), env = process.env } = {}) {
  const known = slotOf(target, home);
  return Boolean(known) && env.AC_LOCKED_CARGO_SLOT === known.slot && fs.existsSync(path.join(home, ".config/ardia/prune-old-versions"));
}

export function pruneOldVersions(target, { own, home = os.homedir(), env = process.env, now = Date.now(), measure = () => null } = {}) {
  if (!mayPruneVersions(target, { home, env })) return { versions: 0, unique: 0 };
  const old = oldVersions(target, { own, home, now });
  const unique = old.length ? (measure(old.map((version) => version.dir))?.together.unique ?? null) : 0;
  for (const { dir } of old) fs.rmSync(dir, { recursive: true });
  return { versions: old.length, unique };
}
