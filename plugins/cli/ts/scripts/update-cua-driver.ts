import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { gunzipSync } from "node:zlib";
import { BUNDLE_ID } from "../src/computer/driver.ts";
import { loadPlist } from "../src/plist.ts";
import { extractMembers, isDir, isFile, type Member, readTarMembers } from "../src/tar.ts";

export type GitHubAsset = { name?: string };
export type GitHubRelease = { tag_name?: string; draft?: boolean; prerelease?: boolean; assets?: GitHubAsset[] };

export type VerifiedSkillFile = {
  name: string;
  bytes: Buffer;
  text: string;
  sha256: string;
  size: number;
};

export type VerifiedRelease = {
  version: string;
  macSha256: string;
  linuxSha256: string;
  linuxBinarySha256: string;
  linuxHelper: Record<string, string>;
  gnomeHelperApiVersion: number | null;
  skillsSha256: string;
  skillsFiles: Record<string, VerifiedSkillFile>;
  codesignVerified: boolean;
};

export type UpdateSummary = {
  previousVersion: string;
  nextVersion: string;
  changedFiles: string[];
  gnomeHelperApiChanged: boolean;
  previousGnomeHelperHash: string;
  nextGnomeHelperHash: string;
  gnomeHelperApiVersion: number | null;
  verified: VerifiedRelease;
};

const RELEASES_API = "https://api.github.com/repos/trycua/cua/releases?per_page=100";
const MAX_RELEASE_PAGES = 10;
const TAG_PREFIX = "cua-driver-rs-v";
const SEMVER_RE = /^([0-9]+)\.([0-9]+)\.([0-9]+)$/;
const HELPER_FILES = [
  "wayland-helper/install.sh",
  "wayland-helper/winrects@cua/extension.js",
  "wayland-helper/winrects@cua/metadata.json",
] as const;
const MAX_DRIVER_DOWNLOAD_BYTES = 256 * 1024 * 1024;
const MAX_SKILLS_DOWNLOAD_BYTES = 4 * 1024 * 1024;
const MAX_SKILLS_EXPANDED_BYTES = 16 * 1024 * 1024;
const MAX_SKILLS_ENTRIES = 256;
const MAX_DRIVER_EXPANDED_BYTES = 512 * 1024 * 1024;
const MAX_DRIVER_ENTRIES = 4096;
const PARITY_INLINE_LIMIT = 16 * 1024;
const MAX_REDIRECTS = 10;
const DOWNLOAD_TIMEOUT_MS = 120_000;
const DEVELOPER_ID_TEAM = "YCK386LBJ7";
export const DEVELOPER_ID_REQUIREMENT =
  `identifier "${BUNDLE_ID}" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] and certificate leaf[field.1.2.840.113635.100.6.1.13] and certificate leaf[subject.OU] = "${DEVELOPER_ID_TEAM}"`;

export function sha256Hex(data: Buffer | string): string {
  return createHash("sha256").update(data).digest("hex");
}

export function parseSemver(version: string): [number, number, number] | null {
  const match = SEMVER_RE.exec(version.trim());
  if (!match) return null;
  return [Number(match[1]), Number(match[2]), Number(match[3])];
}

export function compareSemver(a: string, b: string): number {
  const pa = parseSemver(a);
  const pb = parseSemver(b);
  if (!pa || !pb) throw new Error(`Invalid semver comparison: ${a} vs ${b}`);
  for (let i = 0; i < 3; i += 1) {
    if (pa[i] !== pb[i]) return (pa[i] as number) - (pb[i] as number);
  }
  return 0;
}

export function expectedAssetNames(version: string): { mac: string; linux: string; skills: string } {
  return {
    mac: `cua-driver-rs-${version}-darwin-arm64.tar.gz`,
    linux: `cua-driver-rs-${version}-linux-x86_64.tar.gz`,
    skills: `cua-driver-rs-v${version}-skills.tar.gz`,
  };
}

export function pickLatestRelease(releases: readonly GitHubRelease[], currentVersion: string): string | null {
  let best: string | null = null;
  for (const release of releases) {
    if (release.draft) continue;
    const tag = release.tag_name ?? "";
    const match = /^cua-driver-rs-v([0-9]+\.[0-9]+\.[0-9]+)$/.exec(tag);
    if (!match) continue;
    const version = match[1] as string;
    if (compareSemver(version, currentVersion) <= 0) continue;
    if (!Array.isArray(release.assets)) continue;
    const names = new Set(release.assets.map((asset) => asset.name ?? ""));
    const required = expectedAssetNames(version);
    if (!names.has(required.mac) || !names.has(required.linux) || !names.has(required.skills)) continue;
    if (best === null || compareSemver(version, best) > 0) best = version;
  }
  return best;
}

export function parseNextLink(linkHeader: string | null): string | null {
  if (!linkHeader) return null;
  for (const part of linkHeader.split(",")) {
    const match = /<([^>]+)>\s*;\s*rel="next"/.exec(part.trim());
    if (match) return match[1] as string;
  }
  return null;
}

export async function fetchReleasesPaginated(
  options: { fetchImpl?: typeof fetch; token?: string | undefined; initialUrl?: string; maxPages?: number } = {},
): Promise<GitHubRelease[]> {
  const fetchImpl = options.fetchImpl ?? fetch;
  const maxPages = options.maxPages ?? MAX_RELEASE_PAGES;
  let nextUrl: string | null = options.initialUrl ?? RELEASES_API;
  const all: GitHubRelease[] = [];
  for (let page = 0; page < maxPages && nextUrl !== null; page += 1) {
    const parsed = new URL(nextUrl);
    if (parsed.protocol !== "https:" || parsed.host !== "api.github.com") {
      throw new Error(`Refused release pagination URL: ${nextUrl}`);
    }
    const headers: Record<string, string> = {
      Accept: "application/vnd.github+json",
      "User-Agent": "ardia-cua-updater/1",
    };
    if (options.token) headers.Authorization = `Bearer ${options.token}`;
    const response = await fetchImpl(nextUrl, { headers, redirect: "manual", signal: AbortSignal.timeout(DOWNLOAD_TIMEOUT_MS) });
    if (!response.ok) {
      await response.body?.cancel().catch(() => {});
      throw new Error(`HTTP ${response.status} listing releases at ${nextUrl}`);
    }
    const body = Buffer.from(await response.arrayBuffer());
    if (body.length > 8 * 1024 * 1024) throw new Error(`Releases page exceeded size limit at ${nextUrl}`);
    const batch = JSON.parse(body.toString("utf8")) as unknown;
    if (!Array.isArray(batch)) throw new Error(`Expected array from releases API at ${nextUrl}`);
    all.push(...(batch as GitHubRelease[]));
    nextUrl = parseNextLink(response.headers.get("link"));
  }
  return all;
}

export function readCurrentPinnedState(repoRoot: string): { version: string; expectedCachedSkillFiles: string[]; metadataHash: string } {
  const driverPath = join(repoRoot, "plugins/cli/ts/src/computer/driver.ts");
  const skillPath = join(repoRoot, "plugins/cli/ts/src/cua-skill.ts");
  const driverSource = readFileSync(driverPath, "utf8");
  const skillSource = readFileSync(skillPath, "utf8");
  const versionMatch = /export const VERSION = "([0-9]+\.[0-9]+\.[0-9]+)";/.exec(driverSource);
  if (!versionMatch) throw new Error(`Could not read VERSION from ${driverPath}`);
  const metadataMatch = /"wayland-helper\/winrects@cua\/metadata\.json":\s*"([a-f0-9]{64})"/.exec(driverSource);
  if (!metadataMatch) throw new Error(`Could not read metadata.json sha256 from ${driverPath}`);
  const blockMatch = /export const CACHED_SHA256: Readonly<Record<string, string>> = \{([\s\S]*?)\};/.exec(skillSource);
  if (!blockMatch) throw new Error(`Could not read CACHED_SHA256 from ${skillPath}`);
  const expectedCachedSkillFiles = [...(blockMatch[1] as string).matchAll(/"([^"]+\.md)":\s*"[a-f0-9]{64}"/g)]
    .map((m) => m[1] as string)
    .sort();
  if (expectedCachedSkillFiles.length === 0) throw new Error(`Empty CACHED_SHA256 in ${skillPath}`);
  return {
    version: versionMatch[1] as string,
    expectedCachedSkillFiles,
    metadataHash: metadataMatch[1] as string,
  };
}

export async function downloadBounded(
  url: string,
  maxBytes: number,
  options: { fetchImpl?: typeof fetch; token?: string | undefined } = {},
): Promise<Buffer> {
  const fetchImpl = options.fetchImpl ?? fetch;
  let current = url;
  const initialHost = new URL(url).host;
  const deadline = AbortSignal.timeout(DOWNLOAD_TIMEOUT_MS);
  for (let hop = 0; hop <= MAX_REDIRECTS; hop += 1) {
    const parsed = new URL(current);
    if (parsed.protocol !== "https:") throw new Error(`Refused non-HTTPS URL: ${current}`);
    const headers: Record<string, string> = { "User-Agent": "ardia-cua-updater/1" };
    if (options.token && parsed.host === initialHost) headers.Authorization = `Bearer ${options.token}`;
    const response = await fetchImpl(current, { headers, redirect: "manual", signal: deadline });
    const location = response.headers.get("location");
    if (response.status >= 300 && response.status < 400 && location) {
      await response.body?.cancel().catch(() => {});
      current = new URL(location, current).href;
      continue;
    }
    if (!response.ok) {
      await response.body?.cancel().catch(() => {});
      throw new Error(`HTTP ${response.status} downloading ${current}`);
    }
    const chunks: Buffer[] = [];
    let total = 0;
    const reader = response.body?.getReader();
    if (!reader) {
      const buf = Buffer.from(await response.arrayBuffer());
      if (buf.length > maxBytes) throw new Error(`Download exceeded ${maxBytes} bytes: ${current}`);
      return buf;
    }
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      total += value.byteLength;
      if (total > maxBytes) {
        await reader.cancel().catch(() => {});
        throw new Error(`Download exceeded ${maxBytes} bytes: ${current}`);
      }
      chunks.push(Buffer.from(value));
    }
    return Buffer.concat(chunks);
  }
  throw new Error(`Too many redirects downloading ${url}`);
}

function readBoundedTarGz(archive: Buffer, maxArchiveBytes: number, maxExpandedBytes: number, maxEntries: number): Member[] {
  if (archive.length > maxArchiveBytes) throw new Error(`Archive exceeded ${maxArchiveBytes} bytes`);
  const inflated = gunzipSync(archive, { maxOutputLength: maxExpandedBytes });
  const members = readTarMembers(inflated);
  if (members.length > maxEntries) throw new Error(`Archive exceeded ${maxEntries} entries`);
  return members;
}

function safeMembersUnderTop(entries: readonly Member[], top: string): Member[] {
  const prefix = `${top}/`;
  const kept: Member[] = [];
  const seen = new Set<string>();
  for (const entry of entries) {
    const raw = entry.name;
    if (raw === top || raw === prefix) {
      if (!isDir(entry)) throw new Error(`Top entry ${entry.name} is not a directory`);
      continue;
    }
    if (!raw.startsWith(prefix)) throw new Error(`Unexpected archive entry outside ${top}: ${entry.name}`);
    if (isFile(entry) && raw.endsWith("/")) throw new Error(`Regular file entry has trailing slash: ${entry.name}`);
    const rel = raw.slice(prefix.length).replace(/\/+$/, "");
    if (!rel) continue;
    const parts = rel.split("/");
    if (rel.startsWith("/") || parts.some((part) => part === "" || part === "." || part === "..")) {
      throw new Error(`Unsafe archive entry path: ${entry.name}`);
    }
    if (!isFile(entry) && !isDir(entry)) throw new Error(`Unsupported archive entry type (${entry.type}): ${entry.name}`);
    if (seen.has(rel)) throw new Error(`Duplicate archive entry path: ${rel}`);
    seen.add(rel);
    kept.push({ ...entry, name: rel });
  }
  return kept;
}

function assertElfX8664(binary: Buffer, mode: number, label: string): void {
  if ((mode & 0o111) === 0) throw new Error(`${label} is not marked executable in archive`);
  if (binary.length < 64) throw new Error(`${label} is not a valid 64-bit x86_64 ELF executable`);
  const magicOk = binary[0] === 0x7f && binary[1] === 0x45 && binary[2] === 0x4c && binary[3] === 0x46;
  const class64 = binary[4] === 2;
  const littleEndian = binary[5] === 1;
  const elfVer = binary[6] === 1;
  const eType = binary.readUInt16LE(16);
  const eMachine = binary.readUInt16LE(18);
  const ePhoff = binary.readBigUInt64LE(32);
  const eEhsize = binary.readUInt16LE(52);
  const ePhentsize = binary.readUInt16LE(54);
  const ePhnum = binary.readUInt16LE(56);
  const phEnd = ePhoff + BigInt(ePhentsize) * BigInt(ePhnum);
  if (
    !magicOk ||
    !class64 ||
    !littleEndian ||
    !elfVer ||
    (eType !== 2 && eType !== 3) ||
    eMachine !== 0x3e ||
    eEhsize < 64 ||
    ePhentsize !== 56 ||
    ePhnum < 1 ||
    phEnd > BigInt(binary.length)
  ) {
    throw new Error(`${label} is not a valid 64-bit x86_64 ELF executable`);
  }
}

export function verifyMacArchive(
  archive: Buffer,
  version: string,
  options: { runCodesign?: boolean; codesignBin?: string } = {},
): { sha256: string; codesignVerified: boolean } {
  const sha256 = sha256Hex(archive);
  const top = `cua-driver-rs-${version}-darwin-arm64`;
  const entries = safeMembersUnderTop(
    readBoundedTarGz(archive, MAX_DRIVER_DOWNLOAD_BYTES, MAX_DRIVER_EXPANDED_BYTES, MAX_DRIVER_ENTRIES),
    top,
  );
  const tempRoot = mkdtempSync(join(tmpdir(), "ardia-cua-mac-"));
  try {
    extractMembers(tempRoot, entries);
    const appPath = join(tempRoot, "CuaDriver.app");
    const plistPath = join(appPath, "Contents", "Info.plist");
    const binPath = join(appPath, "Contents", "MacOS", "cua-driver");
    if (!existsSync(plistPath)) throw new Error(`Missing Info.plist in ${top}`);
    if (!existsSync(binPath) || !statSync(binPath).isFile()) throw new Error(`Missing CuaDriver.app binary in ${top}`);
    const plist = loadPlist(readFileSync(plistPath));
    if (!(plist instanceof Map)) throw new Error(`Invalid Info.plist dictionary in ${top}`);
    const bundleId = plist.get("CFBundleIdentifier");
    const bundleVersion = plist.get("CFBundleShortVersionString");
    if (bundleId !== BUNDLE_ID) throw new Error(`Unexpected CFBundleIdentifier: ${String(bundleId)} (expected ${BUNDLE_ID})`);
    if (bundleVersion !== version) throw new Error(`Unexpected CFBundleShortVersionString: ${String(bundleVersion)} (expected ${version})`);
    const shouldCodesign = options.runCodesign ?? process.platform === "darwin";
    if (shouldCodesign) {
      const codesignBin = options.codesignBin ?? "/usr/bin/codesign";
      const verify = spawnSync(codesignBin, ["--verify", "--deep", "--strict", "-R", `=${DEVELOPER_ID_REQUIREMENT}`, appPath], {
        encoding: "utf8",
        timeout: 60_000,
      });
      if (verify.status !== 0) {
        throw new Error(`codesign verification failed for ${top}: ${(verify.stderr || verify.stdout || `exit ${verify.status}`).trim()}`);
      }
    }
    return { sha256, codesignVerified: shouldCodesign };
  } finally {
    rmSync(tempRoot, { recursive: true, force: true });
  }
}

export function verifyLinuxArchive(
  archive: Buffer,
  version: string,
): { sha256: string; binarySha256: string; helper: Record<string, string>; gnomeHelperApiVersion: number | null } {
  const sha256 = sha256Hex(archive);
  const top = `cua-driver-rs-${version}-linux-x86_64`;
  const entries = safeMembersUnderTop(
    readBoundedTarGz(archive, MAX_DRIVER_DOWNLOAD_BYTES, MAX_DRIVER_EXPANDED_BYTES, MAX_DRIVER_ENTRIES),
    top,
  );
  const files = new Map<string, Member>();
  for (const entry of entries) {
    if (isFile(entry)) files.set(entry.name, entry);
  }
  const binaryEntry = files.get("cua-driver");
  if (!binaryEntry || binaryEntry.data.length === 0) throw new Error(`Missing cua-driver binary in ${top}`);
  assertElfX8664(binaryEntry.data, binaryEntry.mode, `${top}/cua-driver`);
  const helper: Record<string, string> = {};
  for (const rel of HELPER_FILES) {
    const entry = files.get(rel);
    if (!entry || entry.data.length === 0) throw new Error(`Missing ${rel} in ${top}`);
    helper[rel] = sha256Hex(entry.data);
  }
  let gnomeHelperApiVersion: number | null = null;
  const metaEntry = files.get("wayland-helper/winrects@cua/metadata.json");
  if (metaEntry) {
    const parsed = JSON.parse(metaEntry.data.toString("utf8")) as { version?: unknown };
    if (typeof parsed.version === "number" && Number.isFinite(parsed.version)) gnomeHelperApiVersion = parsed.version;
  }
  return {
    sha256,
    binarySha256: sha256Hex(binaryEntry.data),
    helper,
    gnomeHelperApiVersion,
  };
}

export function verifySkillsArchive(
  archive: Buffer,
  version: string,
  expectedCachedSkillFiles: readonly string[],
): { sha256: string; files: Record<string, VerifiedSkillFile> } {
  const sha256 = sha256Hex(archive);
  const top = `cua-driver-rs-v${version}-skills`;
  const entries = safeMembersUnderTop(
    readBoundedTarGz(archive, MAX_SKILLS_DOWNLOAD_BYTES, MAX_SKILLS_EXPANDED_BYTES, MAX_SKILLS_ENTRIES),
    top,
  );
  const files: Record<string, VerifiedSkillFile> = {};
  for (const entry of entries) {
    if (!isFile(entry)) throw new Error(`Unexpected directory in skills archive: ${entry.name}`);
    const rel = entry.name;
    if (rel.includes("/") || !rel.endsWith(".md")) throw new Error(`Unexpected skill entry layout: ${rel}`);
    files[rel] = {
      name: rel,
      bytes: entry.data,
      text: entry.data.toString("utf8"),
      sha256: sha256Hex(entry.data),
      size: entry.data.length,
    };
  }
  const actualAll = Object.keys(files).sort();
  const expectedAll = [...new Set([...expectedCachedSkillFiles, "WINDOWS.md"])].sort();
  if (actualAll.length !== expectedAll.length || actualAll.some((name, idx) => name !== expectedAll[idx])) {
    throw new Error(`Skill file set changed: expected [${expectedAll.join(", ")}], got [${actualAll.join(", ")}]`);
  }
  return { sha256, files };
}

function replaceExactlyOnce(source: string, pattern: RegExp, replacement: string, label: string): string {
  const matches = [...source.matchAll(new RegExp(pattern.source, pattern.flags.includes("g") ? pattern.flags : `${pattern.flags}g`))];
  if (matches.length !== 1) throw new Error(`Expected exactly 1 match for ${label}, found ${matches.length}`);
  return source.replace(pattern, replacement);
}

function sortRecordKeys<T>(record: Record<string, T>): Record<string, T> {
  const out: Record<string, T> = {};
  for (const key of Object.keys(record).sort()) out[key] = record[key] as T;
  return out;
}

function collectCaseHashes(
  casesDir: string,
  overrides: Readonly<Record<string, string>> = {},
): { blobs: Set<string>; expected: Set<string> } {
  const blobs = new Set<string>();
  const expected = new Set<string>();
  for (const name of readdirSync(casesDir)) {
    if (!name.endsWith(".json")) continue;
    const raw = overrides[name] ?? readFileSync(join(casesDir, name), "utf8");
    for (const m of raw.matchAll(/"blob"\s*:\s*"([a-f0-9]{64})"/g)) blobs.add(m[1] as string);
    for (const m of raw.matchAll(/"sha256"\s*:\s*"([a-f0-9]{64})"/g)) expected.add(m[1] as string);
  }
  return { blobs, expected };
}

function preserveZeroFractionFloats(originalText: string, serializedText: string): string {
  const floatTokens = new Set<string>();
  for (const match of originalText.matchAll(/"([A-Za-z0-9_]+)": ([0-9]+)\.0(?=[,\n\r }\]])/g)) {
    floatTokens.add(`${match[1]}:${match[2]}`);
  }
  let out = serializedText;
  for (const token of floatTokens) {
    const [key, num] = token.split(":");
    out = out.replaceAll(`"${key}": ${num}`, `"${key}": ${num}.0`);
  }
  return out;
}

interface PlannedFileWrite {
  path: string;
  relPath: string;
  original: string;
  next: string;
}

function planParityFixtureWrites(
  repoRoot: string,
  previousVersion: string,
  nextVersion: string,
  verified: VerifiedRelease,
): PlannedFileWrite[] {
  const parityDir = join(repoRoot, "plugins/cli/ts/tests/parity");
  const casesDir = join(parityDir, "cases");
  const computerPath = join(casesDir, "computer.json");
  const skillsPath = join(casesDir, "skills.json");
  const blobsPath = join(parityDir, "blobs.json");
  const expectedBlobsPath = join(parityDir, "expected-blobs.json");

  const computerRaw = readFileSync(computerPath, "utf8");
  const computerUpdated = computerRaw
    .replaceAll(`cua-driver ${previousVersion}`, `cua-driver ${nextVersion}`)
    .replaceAll(`cua-driver is pinned at ${previousVersion}`, `cua-driver is pinned at ${nextVersion}`);

  const blobsRaw = readFileSync(blobsPath, "utf8");
  const expectedBlobsRaw = readFileSync(expectedBlobsPath, "utf8");
  const blobs = JSON.parse(blobsRaw) as Record<string, { text?: string; base64?: string }>;
  const expectedBlobs = JSON.parse(expectedBlobsRaw) as Record<string, { text?: string; base64?: string }>;
  const skillsRaw = readFileSync(skillsPath, "utf8");
  const skillsCases = JSON.parse(skillsRaw) as Array<Record<string, unknown>>;

  const oldFixturePrefix = `cli-home/cua-driver/${previousVersion}/skills/`;
  const newFixturePrefix = `cli-home/cua-driver/${nextVersion}/skills/`;
  const oldBlobCandidates = new Set<string>();
  const oldExpectedCandidates = new Set<string>();

  for (const skillFile of Object.values(verified.skillsFiles)) {
    blobs[skillFile.sha256] = { base64: skillFile.bytes.toString("base64") };
  }

  for (const testCase of skillsCases) {
    const files = testCase.files as Record<string, unknown> | undefined;
    if (files && typeof files === "object") {
      const rebuilt: Record<string, unknown> = {};
      for (const [key, val] of Object.entries(files)) {
        if (key.startsWith(oldFixturePrefix)) {
          if (val && typeof val === "object" && typeof (val as { blob?: unknown }).blob === "string") {
            oldBlobCandidates.add((val as { blob: string }).blob);
          }
          const name = key.slice(oldFixturePrefix.length);
          const skill = verified.skillsFiles[name];
          if (!skill) throw new Error(`Missing skill ${name} for parity fixture ${key}`);
          rebuilt[`${newFixturePrefix}${name}`] = { blob: skill.sha256 };
        } else {
          rebuilt[key] = val;
        }
      }
      testCase.files = rebuilt;
    }

    for (const expectedKey of ["expected", "expected_linux"] as const) {
      const expected = testCase[expectedKey] as
        | { stdout?: { text?: unknown }; stderr?: { text?: unknown }; files?: Record<string, unknown> }
        | undefined;
      if (!expected || typeof expected !== "object") continue;
      if (typeof expected.stdout?.text === "string") {
        expected.stdout.text = expected.stdout.text.replaceAll(`cua-driver ${previousVersion}`, `cua-driver ${nextVersion}`);
      }
      if (typeof expected.stderr?.text === "string") {
        expected.stderr.text = expected.stderr.text.replaceAll(`cua-driver ${previousVersion}`, `cua-driver ${nextVersion}`);
      }
      if (!expected.files || typeof expected.files !== "object") continue;
      for (const [filePath, entry] of Object.entries(expected.files)) {
        if (!Array.isArray(entry) || entry.length < 4 || entry[0] !== "written" || entry[1] !== "file") continue;
        const payload = entry[3] as Record<string, unknown>;
        if (!payload || typeof payload !== "object") continue;
        const markerMatch = /\/cua-driver\/\.ardia-skill$/.test(filePath);
        if (markerMatch && typeof payload.text === "string") {
          payload.text = payload.text
            .replaceAll(`cua-driver-rs-v${previousVersion}`, `cua-driver-rs-v${nextVersion}`)
            .replaceAll(`"version": "${previousVersion}"`, `"version": "${nextVersion}"`);
          continue;
        }
        const skillMatch = /\/cua-driver\/([^/]+\.md)$/.exec(filePath);
        if (!skillMatch) continue;
        const skillName = skillMatch[1] as string;
        const skill = verified.skillsFiles[skillName];
        if (!skill) continue;
        if (typeof payload.sha256 === "string") oldExpectedCandidates.add(payload.sha256);
        if (skill.size > PARITY_INLINE_LIMIT) {
          entry[3] = { sha256: skill.sha256, size: skill.size };
          expectedBlobs[skill.sha256] = { base64: skill.bytes.toString("base64") };
        } else {
          entry[3] = { text: skill.text };
        }
      }
    }
  }

  const serializedSkills = preserveZeroFractionFloats(skillsRaw, `${JSON.stringify(skillsCases, null, 1)}\n`);
  const referenced = collectCaseHashes(casesDir, {
    "computer.json": computerUpdated,
    "skills.json": serializedSkills,
  });
  for (const key of oldBlobCandidates) {
    if (!referenced.blobs.has(key)) delete blobs[key];
  }
  for (const key of oldExpectedCandidates) {
    if (!referenced.expected.has(key)) delete expectedBlobs[key];
  }

  return [
    {
      path: blobsPath,
      relPath: "plugins/cli/ts/tests/parity/blobs.json",
      original: blobsRaw,
      next: `${JSON.stringify(sortRecordKeys(blobs), null, 2)}\n`,
    },
    {
      path: expectedBlobsPath,
      relPath: "plugins/cli/ts/tests/parity/expected-blobs.json",
      original: expectedBlobsRaw,
      next: `${JSON.stringify(sortRecordKeys(expectedBlobs), null, 2)}\n`,
    },
    {
      path: computerPath,
      relPath: "plugins/cli/ts/tests/parity/cases/computer.json",
      original: computerRaw,
      next: computerUpdated,
    },
    {
      path: skillsPath,
      relPath: "plugins/cli/ts/tests/parity/cases/skills.json",
      original: skillsRaw,
      next: serializedSkills,
    },
  ];
}

function commitPlannedWrites(
  writes: readonly PlannedFileWrite[],
  writeFile: (path: string, content: string) => void = (path, content) => writeFileSync(path, content),
): void {
  const attempted: PlannedFileWrite[] = [];
  try {
    for (const item of writes) {
      attempted.push(item);
      writeFile(item.path, item.next);
    }
  } catch (error) {
    const rollbackErrors: string[] = [];
    for (let i = attempted.length - 1; i >= 0; i -= 1) {
      const item = attempted[i] as PlannedFileWrite;
      try {
        writeFileSync(item.path, item.original);
      } catch (rollbackError) {
        rollbackErrors.push(
          `${item.relPath}: ${rollbackError instanceof Error ? rollbackError.message : String(rollbackError)}`,
        );
      }
    }
    if (rollbackErrors.length > 0) {
      const primary = error instanceof Error ? error.message : String(error);
      throw new Error(`${primary} (rollback failed: ${rollbackErrors.join("; ")})`);
    }
    throw error;
  }
}

export function applyUpdate(
  repoRoot: string,
  previousVersion: string,
  previousMetadataHash: string,
  verified: VerifiedRelease,
  options: { writeFile?: (path: string, content: string) => void } = {},
): UpdateSummary {
  if (!verified.codesignVerified) {
    throw new Error("Refusing to write cua-driver pins without Apple Developer ID codesign verification");
  }
  const driverPath = join(repoRoot, "plugins/cli/ts/src/computer/driver.ts");
  const skillPath = join(repoRoot, "plugins/cli/ts/src/cua-skill.ts");

  const driverOriginal = readFileSync(driverPath, "utf8");
  let driverSource = driverOriginal;
  driverSource = replaceExactlyOnce(driverSource, /export const VERSION = "[0-9]+\.[0-9]+\.[0-9]+";/, `export const VERSION = "${verified.version}";`, "driver.ts VERSION");
  driverSource = replaceExactlyOnce(driverSource, /export const DRIVER_SHA256 = "[a-f0-9]{64}";/, `export const DRIVER_SHA256 = "${verified.macSha256}";`, "driver.ts DRIVER_SHA256");
  driverSource = replaceExactlyOnce(driverSource, /export const SKILLS_SHA256 = "[a-f0-9]{64}";/, `export const SKILLS_SHA256 = "${verified.skillsSha256}";`, "driver.ts SKILLS_SHA256");
  driverSource = replaceExactlyOnce(driverSource, /sha256: "[a-f0-9]{64}",/, `sha256: "${verified.linuxSha256}",`, "driver.ts linux sha256");
  driverSource = replaceExactlyOnce(driverSource, /binarySha256: "[a-f0-9]{64}",/, `binarySha256: "${verified.linuxBinarySha256}",`, "driver.ts linux binarySha256");
  for (const rel of HELPER_FILES) {
    const escaped = rel.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    driverSource = replaceExactlyOnce(
      driverSource,
      new RegExp(`"${escaped}": "[a-f0-9]{64}",`),
      `"${rel}": "${verified.linuxHelper[rel]}",`,
      `driver.ts helper ${rel}`,
    );
  }

  const skillOriginal = readFileSync(skillPath, "utf8");
  let skillSource = skillOriginal;
  skillSource = replaceExactlyOnce(skillSource, /export const CUA_VERSION = "[0-9]+\.[0-9]+\.[0-9]+";/, `export const CUA_VERSION = "${verified.version}";`, "cua-skill.ts CUA_VERSION");
  skillSource = replaceExactlyOnce(skillSource, /const SKILLS_SHA256 = "[a-f0-9]{64}";/, `const SKILLS_SHA256 = "${verified.skillsSha256}";`, "cua-skill.ts SKILLS_SHA256");
  const cachedLines = Object.keys(verified.skillsFiles)
    .filter((name) => name !== "WINDOWS.md")
    .sort()
    .map((name) => `  "${name}": "${verified.skillsFiles[name]?.sha256}",`)
    .join("\n");
  skillSource = replaceExactlyOnce(
    skillSource,
    /export const CACHED_SHA256: Readonly<Record<string, string>> = \{[\s\S]*?\};/,
    `export const CACHED_SHA256: Readonly<Record<string, string>> = {\n${cachedLines}\n};`,
    "cua-skill.ts CACHED_SHA256",
  );

  const parityWrites = planParityFixtureWrites(repoRoot, previousVersion, verified.version, verified);
  const plannedWrites: PlannedFileWrite[] = [
    {
      path: driverPath,
      relPath: "plugins/cli/ts/src/computer/driver.ts",
      original: driverOriginal,
      next: driverSource,
    },
    {
      path: skillPath,
      relPath: "plugins/cli/ts/src/cua-skill.ts",
      original: skillOriginal,
      next: skillSource,
    },
    ...parityWrites,
  ];
  commitPlannedWrites(plannedWrites, options.writeFile);
  const nextMetadataHash = verified.linuxHelper["wayland-helper/winrects@cua/metadata.json"] ?? "";

  return {
    previousVersion,
    nextVersion: verified.version,
    changedFiles: plannedWrites.map((item) => item.relPath),
    gnomeHelperApiChanged: nextMetadataHash !== previousMetadataHash,
    previousGnomeHelperHash: previousMetadataHash,
    nextGnomeHelperHash: nextMetadataHash,
    gnomeHelperApiVersion: verified.gnomeHelperApiVersion,
    verified,
  };
}

export function formatSummaryMarkdown(summary: UpdateSummary): string {
  const { verified } = summary;
  const helperNote = summary.gnomeHelperApiChanged
    ? `Changed (API version: ${verified.gnomeHelperApiVersion ?? "unknown"})`
    : `Unchanged (API version: ${verified.gnomeHelperApiVersion ?? "unknown"})`;
  return [
    `Automated pinned \`cua-driver\` update from \`${summary.previousVersion}\` to \`${summary.nextVersion}\`.`,
    "",
    `- Release: https://github.com/trycua/cua/releases/tag/cua-driver-rs-v${summary.nextVersion}`,
    `- macOS \`darwin-arm64\` SHA256: \`${verified.macSha256}\` (Apple Developer ID \`codesign --verify --deep --strict\` verified: \`${BUNDLE_ID}\`, \`${DEVELOPER_ID_TEAM}\`)`,
    `- Linux \`linux-x86_64\` SHA256: \`${verified.linuxSha256}\` (x86_64 ELF binary: \`${verified.linuxBinarySha256}\`; tar/ELF validated and hash-pinned — not signature-verified because upstream does not publish detached Linux signatures)`,
    `- Linux GNOME Wayland helper: ${helperNote}`,
    `- Skills archive SHA256: \`${verified.skillsSha256}\` (${Object.keys(verified.skillsFiles).length} markdown files validated and hash-pinned — not signature-verified; review diff before merging)`,
    "",
  ].join("\n");
}

function parseArgs(argv: string[]): { check: boolean; version: string | null; summaryOut: string | null; repoRoot: string } {
  let check = false;
  let version: string | null = null;
  let summaryOut: string | null = null;
  let repoRoot = resolve(import.meta.dir, "../../../..");
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--check") check = true;
    else if (arg === "--version") version = argv[++i] ?? null;
    else if (arg === "--summary-out") summaryOut = argv[++i] ?? null;
    else if (arg === "--repo-root") repoRoot = resolve(argv[++i] ?? ".");
    else throw new Error(`Unknown option: ${arg}`);
  }
  return { check, version, summaryOut, repoRoot };
}

async function main(): Promise<void> {
  const opts = parseArgs(process.argv.slice(2));
  const token = process.env.GITHUB_TOKEN || process.env.GH_TOKEN || undefined;
  const current = readCurrentPinnedState(opts.repoRoot);

  let targetVersion = opts.version;
  if (targetVersion !== null) {
    if (!parseSemver(targetVersion)) throw new Error(`Invalid --version: ${targetVersion}`);
    if (compareSemver(targetVersion, current.version) <= 0) {
      process.stdout.write(`${JSON.stringify({ updated: false, currentVersion: current.version, latestVersion: targetVersion })}\n`);
      return;
    }
  } else {
    const releases = await fetchReleasesPaginated({ token });
    targetVersion = pickLatestRelease(releases, current.version);
    if (!targetVersion) {
      process.stdout.write(`${JSON.stringify({ updated: false, currentVersion: current.version, latestVersion: current.version })}\n`);
      return;
    }
  }

  if (opts.check) {
    process.stdout.write(`${JSON.stringify({ updated: false, updateAvailable: true, currentVersion: current.version, latestVersion: targetVersion })}\n`);
    return;
  }

  if (process.platform !== "darwin") {
    throw new Error("Applying cua-driver updates requires macOS for Apple Developer ID codesign verification");
  }

  const assets = expectedAssetNames(targetVersion);
  const baseUrl = `https://github.com/trycua/cua/releases/download/cua-driver-rs-v${targetVersion}`;
  const [macArchive, linuxArchive, skillsArchive] = await Promise.all([
    downloadBounded(`${baseUrl}/${assets.mac}`, MAX_DRIVER_DOWNLOAD_BYTES),
    downloadBounded(`${baseUrl}/${assets.linux}`, MAX_DRIVER_DOWNLOAD_BYTES),
    downloadBounded(`${baseUrl}/${assets.skills}`, MAX_SKILLS_DOWNLOAD_BYTES),
  ]);

  const mac = verifyMacArchive(macArchive, targetVersion, { runCodesign: true });
  const linux = verifyLinuxArchive(linuxArchive, targetVersion);
  const skills = verifySkillsArchive(skillsArchive, targetVersion, current.expectedCachedSkillFiles);

  const verified: VerifiedRelease = {
    version: targetVersion,
    macSha256: mac.sha256,
    linuxSha256: linux.sha256,
    linuxBinarySha256: linux.binarySha256,
    linuxHelper: linux.helper,
    gnomeHelperApiVersion: linux.gnomeHelperApiVersion,
    skillsSha256: skills.sha256,
    skillsFiles: skills.files,
    codesignVerified: mac.codesignVerified,
  };

  const summary = applyUpdate(opts.repoRoot, current.version, current.metadataHash, verified);
  if (opts.summaryOut) writeFileSync(opts.summaryOut, formatSummaryMarkdown(summary));
  process.stdout.write(
    `${JSON.stringify({
      updated: true,
      previousVersion: summary.previousVersion,
      nextVersion: summary.nextVersion,
      gnomeHelperApiChanged: summary.gnomeHelperApiChanged,
      gnomeHelperApiVersion: summary.gnomeHelperApiVersion,
      codesignVerified: verified.codesignVerified,
      changedFiles: summary.changedFiles,
    })}\n`,
  );
}

if (import.meta.main) {
  main().catch((error: unknown) => {
    process.stderr.write(`${error instanceof Error ? error.message : String(error)}\n`);
    process.exit(1);
  });
}
