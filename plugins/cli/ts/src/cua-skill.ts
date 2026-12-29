import { createHash } from "node:crypto";
import { lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, unlinkSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { rollbackOnStop, stopPoint } from "./after-update.ts";
import { join, LINUX } from "./paths.ts";
import { toStderr } from "./printable.ts";
import { readTar, TarError } from "./tar.ts";
import { cliHome } from "./usage.ts";
import { cliVersion } from "./version.ts";

export const CUA_VERSION = "0.73.1";
const SKILLS_SHA256 = "289a39815be0e74372c2fdba5d2c845d803a4871dccdf0e6449ad770b5bddb60";
const RELEASE_URL = `https://github.com/trycua/cua/releases/download/cua-driver-rs-v${CUA_VERSION}`;
const SKILLS_ASSET = `cua-driver-rs-v${CUA_VERSION}-skills.tar.gz`;
const SKILLS_TOP = `cua-driver-rs-v${CUA_VERSION}-skills`;
const OTHER_PLATFORM_DOCS: Readonly<Record<"macos" | "linux", readonly string[]>> = { macos: ["LINUX.md", "WINDOWS.md"], linux: ["MACOS.md", "WINDOWS.md"] };
const DOWNLOAD_TIMEOUT_MS = 60_000;
const MAX_ARCHIVE_BYTES = 4 * 1024 * 1024;
const MAX_EXPANDED_BYTES = 16 * 1024 * 1024;
const MAX_ENTRIES = 256;
export const CACHED_SHA256: Readonly<Record<string, string>> = {
  "BROWSER.md": "9d3507f67eab30b1758bbdfc08675c1e59b60a5aeab0393edf001ad620472b9d",
  "EMBEDDING.md": "2e601a02b0a6a6f09ebb7366299fb59be609216f42443d4be97ccbb9ff3470a0",
  "LINUX.md": "6a8d161bf6557abb5ad6dbf0da6929bc089d163ce9e17517584303ef68177bf6",
  "MACOS.md": "4c2e03b67e4a458b9dc37c098ec17427b0078523170c40a5eb7ea4ee79db94aa",
  "README.md": "ac61b12f47f6578741b50ebc38bd472e32a06490a2f486578a2aa49cb5e35ec6",
  "RECORDING.md": "2eee60dc1b0f93bfa6fb55a9b5dc1545af0b39f6f4d41f253f16e59894dfaf54",
  "RUNTIME.md": "8468827630a48ed991a6ba1aefa4c93dfb1da78ccda88f5ee399b91d5efa7b3c",
  "SKILL.md": "b9369573324f92855e96f50814d9d5dccb01098ca91942362ac184a717c1227d",
  "VISUAL.md": "46e4bc53ba678f7922f4b809d7515405ca1b19a8aaf52df1d9ae59893ef7be6b",
  "WORKFLOW.md": "bc9eecd15371d9e793fd39e2b06dd01cdf88551ecc0ef106f24059008500afe7",
};
const MAX_REDIRECTS = 10;

export const skillHost: { platform: "macos" | "linux" } = { platform: LINUX ? "linux" : "macos" };
export const skillFs: { rename: (from: string, to: string) => void; fetch: (input: string, init: RequestInit) => Promise<Response>; sha256: string } = {
  rename: renameSync,
  fetch: (input, init) => fetch(input, init),
  sha256: SKILLS_SHA256,
};

function pinnedFiles(): string[] {
  return Object.keys(CACHED_SHA256).filter((name) => keepsSkillFile(name));
}

export class Refused extends Error {}

function say(line: string): void {
  toStderr(`${line}\n`);
}

export function versionHome(): string {
  return join(cliHome(), "cua-driver", CUA_VERSION);
}

export function keepsSkillFile(inner: string): boolean {
  return !inner.includes("/") && inner.endsWith(".md") && !OTHER_PLATFORM_DOCS[skillHost.platform].includes(inner);
}

async function download(url: string): Promise<Buffer> {
  if (!url.startsWith("https://")) throw new Refused(`refused a download that isn't https: ${url}`);
  const deadline = AbortSignal.timeout(DOWNLOAD_TIMEOUT_MS);
  let current = url;
  for (let hops = 0; ; hops += 1) {
    const response = await skillFs.fetch(current, { headers: { "User-Agent": `ardia/${cliVersion()}` }, redirect: "manual", signal: deadline });
    const location = response.headers.get("location");
    if (response.status >= 300 && response.status < 400 && location !== null) {
      await response.body?.cancel().catch(() => {});
      const next = new URL(location, current).href;
      if (!next.startsWith("https://")) throw new Error(`<urlopen error refused a redirect to ${next}>`);
      if (hops >= MAX_REDIRECTS) throw new Error(`HTTP Error ${response.status}: The HTTP server returned a redirect error that would lead to an infinite loop.`);
      current = next;
      continue;
    }
    if (response.status < 200 || response.status >= 300) {
      await response.body?.cancel().catch(() => {});
      throw new Error(`HTTP Error ${response.status}: ${response.statusText}`);
    }
    const chunks: Buffer[] = [];
    let total = 0;
    const reader = response.body?.getReader();
    while (reader !== undefined) {
      const { done, value } = await reader.read();
      if (done) break;
      total += value.length;
      if (total > MAX_ARCHIVE_BYTES) {
        await reader.cancel().catch(() => {});
        throw new Error(`the download is over ${MAX_ARCHIVE_BYTES} bytes`);
      }
      chunks.push(Buffer.from(value));
    }
    return Buffer.concat(chunks);
  }
}

async function fetchVerified(asset: string, expected: string): Promise<Buffer> {
  say(`step download ${RELEASE_URL}/${asset}`);
  let archive: Buffer;
  try {
    archive = await download(`${RELEASE_URL}/${asset}`);
  } catch (error) {
    if (error instanceof Refused) throw error;
    throw new Refused(`couldn't download ${asset}: ${(error as Error)?.message ?? String(error)}`);
  }
  const actual = createHash("sha256").update(archive).digest("hex");
  if (actual !== expected) throw new Refused(`checksum mismatch for ${asset}: expected ${expected}, got ${actual}; nothing was installed`);
  say(`step verify ${asset} sha256 ${actual}`);
  return archive;
}

function extract(archive: Buffer, name: string, top: string, dest: string, keep: (inner: string) => boolean): string[] {
  let entries;
  try {
    entries = readTar(gunzipSync(archive, { maxOutputLength: MAX_EXPANDED_BYTES }));
    if (entries.length > MAX_ENTRIES) throw new TarError(`more than ${MAX_ENTRIES} entries`);
  } catch (error) {
    if (error instanceof TarError || error instanceof Error) throw new Refused(`couldn't read ${name}: ${error.message}`);
    throw error;
  }
  const kept: { inner: string; entry: (typeof entries)[number] }[] = [];
  for (const entry of entries) {
    const parts = entry.name.replace(/\/+$/, "").split("/");
    if (parts[0] !== top || parts.some((part) => part === "" || part === "." || part === "..")) {
      throw new Refused(`${name} has an entry outside ${top}/: ${entry.name}`);
    }
    const inner = parts.slice(1).join("/");
    if (inner === "" || !keep(inner)) continue;
    if (entry.type === "other") throw new Refused(`${name} has a link or special file: ${entry.name}`);
    kept.push({ inner, entry });
  }
  const taken: string[] = [];
  for (const { inner, entry } of kept) {
    const target = join(dest, inner);
    if (entry.type === "dir") mkdirSync(target, { recursive: true });
    else {
      writeFileSync(target, entry.data, { mode: 0o644 });
      taken.push(inner);
    }
  }
  return taken;
}

function isRealDir(path: string): boolean {
  try {
    return lstatSync(path).isDirectory();
  } catch {
    return false;
  }
}

function cacheIsIntact(folder: string): boolean {
  const kept = readdirSync(folder).filter((name) => keepsSkillFile(name));
  if (kept.length !== pinnedFiles().length) return false;
  return kept.every((name) => {
    try {
      const info = lstatSync(join(folder, name));
      return info.isFile() && createHash("sha256").update(readFileSync(join(folder, name))).digest("hex") === CACHED_SHA256[name];
    } catch {
      return false;
    }
  });
}

export async function skillPack(): Promise<Map<string, Buffer>> {
  const home = versionHome();
  const folder = join(home, "skills");
  if (!(isRealDir(folder) && cacheIsIntact(folder))) {
    mkdirSync(home, { recursive: true });
    const work = mkdtempSync(join(home, ".skills-"));
    const forget = rollbackOnStop(() => rmSync(work, { recursive: true, force: true }));
    try {
      const archive = await fetchVerified(SKILLS_ASSET, skillFs.sha256);
      const staged = join(work, "skills");
      mkdirSync(staged);
      const names = extract(archive, SKILLS_ASSET, SKILLS_TOP, staged, keepsSkillFile);
      if (!names.includes("SKILL.md")) throw new Refused(`${SKILLS_ASSET} has no SKILL.md`);
      if (!cacheIsIntact(staged)) throw new Refused(`${SKILLS_ASSET} doesn't hold the files this ardia pins`);
      stopPoint();
      let existing;
      try {
        existing = lstatSync(folder);
      } catch {
        existing = undefined;
      }
      if (existing?.isSymbolicLink()) unlinkSync(folder);
      else if (existing !== undefined) rmSync(folder, { recursive: true, force: true });
      try {
        skillFs.rename(staged, folder);
      } catch (error) {
        if (!(isRealDir(folder) && cacheIsIntact(folder))) throw error;
      }
    } finally {
      forget();
      rmSync(work, { recursive: true, force: true });
    }
  }
  const pack = new Map<string, Buffer>();
  for (const name of readdirSync(folder).sort()) {
    const path = join(folder, name);
    let info;
    try {
      info = lstatSync(path);
    } catch {
      continue;
    }
    if (info.isFile() && keepsSkillFile(name)) pack.set(name, readFileSync(path));
  }
  return pack;
}
