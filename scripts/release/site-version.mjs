#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { linuxTarball, macDmg, windowsInstaller } from "../../apps/site/src/data/desktopAssets.ts";
import { compareVersions } from "../../apps/site/src/data/versions.ts";
import { REPO } from "../lib/repo.mjs";
import { channelOf } from "./preflight.mjs";

const [version] = process.argv.slice(2);
const channel = channelOf(version);
const usable = channel || version === "--published";
const root = usable && execFileSync("git", ["rev-parse", "--show-toplevel"], { encoding: "utf8" }).trim();
const releasePath = `${root}/apps/site/src/data/release.json`;
const release = usable && JSON.parse(readFileSync(releasePath, "utf8"));

function publishedAssets(version, optional = false) {
  let result;
  try {
    result = execFileSync("gh", ["release", "view", `v${version}`, "-R", REPO, "--json", "assets,isDraft,isPrerelease"], {
      encoding: "utf8", stdio: "pipe",
    });
  } catch (error) {
    if (!optional) throw error;
    const reason = error.stderr?.trim() || error.message;
    if (reason !== "release not found") console.warn(`Warning: skipping v${version} downloads after GitHub lookup failed: ${reason}`);
    return [];
  }
  const { assets, isDraft, isPrerelease } = JSON.parse(result);
  if (optional && isDraft) return [];
  if (isDraft || isPrerelease !== (channelOf(version) === "nightly")) {
    throw new Error(`v${version} is not a published ${channelOf(version)} release`);
  }
  return assets;
}

function publishedAndroid() {
  const jq = '.[] | select(.tag_name | startswith("android-v")) | {tag_name, draft, assets: [.assets[] | {name, state}]}';
  let result;
  try {
    result = execFileSync("gh", ["api", "--paginate", `repos/${REPO}/releases?per_page=100`, "--jq", jq], { encoding: "utf8", stdio: "pipe" });
  } catch (error) {
    console.warn(`Warning: keeping Android ${release.android} after GitHub lookup failed: ${error.stderr?.trim() || error.message}`);
    return release.android;
  }
  const versions = result.split("\n").filter(Boolean).map((line) => JSON.parse(line)).flatMap(({ tag_name, draft, assets }) => {
    const version = tag_name.slice("android-v".length);
    const uploaded = assets.some(({ name, state }) => name === `Ardia-${version}.apk` && state === "uploaded");
    return !draft && uploaded && channelOf(version) === "stable" ? [version] : [];
  });
  return versions.sort(compareVersions).at(-1) ?? release.android;
}

function newerThan(version, current) {
  return !current || compareVersions(version, current) > 0;
}

function updatePcDownloads(version, assets) {
  const uploaded = (name) => assets.some((asset) => asset.name === name && asset.state === "uploaded");
  if (newerThan(version, release.linux) && uploaded(linuxTarball(version))) release.linux = version;
  if (newerThan(version, release.linuxArm64) && uploaded(linuxTarball(version, "arm64"))) release.linuxArm64 = version;
  const bothInstallers = ["x64", "arm64"].every((arch) => uploaded(windowsInstaller(version, arch)));
  if (newerThan(version, release.windows) && bothInstallers) release.windows = version;
}

function saveDownloads() {
  writeFileSync(releasePath, `${JSON.stringify(release)}\n`);
  console.log(`site: Mac ${release.version}, Linux ${release.linux} (ARM64 ${release.linuxArm64}), Windows ${release.windows}, Android ${release.android}`);
}

function refreshPublished() {
  const candidates = readdirSync(`${root}/apps/site/src/content/release-notes`)
    .filter((file) => file.endsWith(".md"))
    .map((file) => file.slice(0, -3))
    .filter(channelOf)
    .sort((a, b) => compareVersions(b, a));
  for (const candidate of candidates) {
    if (![release.windows, release.linux, release.linuxArm64].some((current) => newerThan(candidate, current))) break;
    updatePcDownloads(candidate, publishedAssets(candidate, true));
  }
  release.android = publishedAndroid();
  saveDownloads();
}

function publish() {
  const assets = publishedAssets(version);
  const linuxName = linuxTarball(version);
  const linux = assets.find((asset) => asset.name === linuxName);
  if (channel === "stable" && compareVersions(version, release.version) < 0) {
    throw new Error(`v${version} is older than the current stable release v${release.version}`);
  }

  const dmgName = macDmg(version);
  const dmg = assets.find((asset) => asset.name === dmgName);
  if (channel === "stable" && !dmg) {
    console.error(`v${version} has no ${dmgName}: publish it first`);
    process.exitCode = 1;
    return;
  }

  if (linux) {
    const pinned = ({ name, state, digest }) => {
      const sha256 = /^sha256:([a-f0-9]{64})$/.exec(digest);
      if (state !== "uploaded" || !sha256) {
        throw new Error(`Run site-version.mjs again once GitHub has uploaded ${name} and published its SHA-256`);
      }
      return { version, hash: `sha256-${Buffer.from(sha256[1], "hex").toString("base64")}` };
    };
    const armName = linuxTarball(version, "arm64");
    const arm = assets.find((asset) => asset.name === armName);
    const [next, nextArm] = [pinned(linux), arm && pinned(arm)];
    for (const output of channel === "stable" ? ["stable", "nightly"] : ["nightly"]) {
      const pin = `${root}/packaging/nix/${output}.json`;
      const current = JSON.parse(readFileSync(pin, "utf8"));
      if (compareVersions(version, current.version) < 0) {
        if (output !== channel) continue;
        throw new Error(`v${version} is older than the ${output} Nix pin v${current.version}`);
      }
      writeFileSync(pin, `${JSON.stringify({ ...next, arm64: nextArm ?? current.arm64 }, null, 2)}\n`);
      console.log(`Nix ${output}: pinned ${linuxName} (${next.hash})`);
      if (nextArm) console.log(`Nix ${output}: pinned ${armName} (${nextArm.hash})`);
      else console.log(`note: v${version} has no ${armName}, so the ${output} Nix pin for ARM64 stays on ${current.arm64.version}`);
    }
  } else {
    console.log(`note: v${version} has no ${linuxName}, so the Linux download and ${channel} Nix pin stay unchanged`);
  }

  updatePcDownloads(version, assets);
  if (channel === "nightly") {
    saveDownloads();
    return;
  }

  const intelName = macDmg(version, true);
  if (assets.some((asset) => asset.name === intelName)) release.intel = version;
  else console.log(`note: v${version} has no ${intelName}, so the Intel Mac download stays on ${release.intel ?? "the Intel nightly"}`);

  release.version = version;
  release.dmgBytes = dmg.size;
  saveDownloads();

  const megabytes = Math.round(dmg.size / 1e6);
  const readmePath = `${root}/README.md`;
  const readme = readFileSync(readmePath, "utf8");
  const updated = readme
    .replace(/releases\/(?:latest\/download|download\/v[\d.]+)\/Ardia-[\d.]+\.dmg/g, `releases/download/v${version}/${dmgName}`)
    .replace(/Download Ardia [\d.]+/g, `Download Ardia ${version}`)
    .replace(/\d+ MB DMG/g, `${megabytes} MB DMG`)
    .replace(/It’s \d+ MB/g, `It’s ${megabytes} MB`);
  writeFileSync(readmePath, updated);
  console.log(`site and README: Ardia ${version}, ${megabytes} MB (${dmg.size} bytes); Intel Mac ${release.intel ?? "nightly only"}`);
}

if (!usable) {
  console.error(
    "usage: site-version.mjs <version> | --published: refresh the published downloads and matching Nix pin (also the README for stable releases)",
  );
  process.exitCode = 64;
} else if (version === "--published") refreshPublished();
else publish();
