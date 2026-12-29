#!/usr/bin/env node
import { existsSync, realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";

const STABLE = /^v?(\d+)\.(\d+)\.(\d+)$/;
export const PAGE_SIZE = 100;
export const MAX_PAGES = 10;

export function stableParts(version) {
  const match = STABLE.exec(version ?? "");
  return match ? match.slice(1, 4).map(Number) : null;
}

export function compareStable(a, b) {
  const x = stableParts(a);
  const y = stableParts(b);
  for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return x[i] - y[i];
  return 0;
}

export function previousStable(releases, candidate) {
  if (!stableParts(candidate)) throw new Error(`the candidate ${candidate} isn't a stable version`);
  const below = releases
    .filter((release) => release && !release.draft && !release.prerelease && stableParts(release.tag_name))
    .filter((release) => (release.assets ?? []).some((asset) => asset.name === `Ardia-${release.tag_name.replace(/^v/, "")}.dmg`))
    .map((release) => release.tag_name.replace(/^v/, ""))
    .filter((version) => compareStable(version, candidate) < 0)
    .sort(compareStable);
  return below.at(-1) ?? "";
}

export async function findPreviousStable(candidate, fetchPage, { maxPages = MAX_PAGES } = {}) {
  if (!stableParts(candidate)) throw new Error(`the candidate ${candidate} isn't a stable version`);
  const seen = [];
  for (let page = 1; page <= maxPages; page++) {
    const releases = await fetchPage(page);
    if (!Array.isArray(releases)) throw new Error(`page ${page} of the releases isn't a list`);
    seen.push(...releases);
    const found = previousStable(seen, candidate);
    if (found || releases.length < PAGE_SIZE) return found;
  }
  return "";
}

export function githubPages(repo, token = process.env.GH_TOKEN) {
  return async (page) => {
    const response = await fetch(`https://api.github.com/repos/${repo}/releases?per_page=${PAGE_SIZE}&page=${page}`, {
      headers: { Accept: "application/vnd.github+json", ...(token ? { Authorization: `Bearer ${token}` } : {}) },
    });
    if (!response.ok) {
      await response.body?.cancel().catch(() => {});
      throw new Error(`GitHub answered ${response.status} for page ${page} of the releases`);
    }
    return response.json();
  };
}

async function main() {
  const candidate = process.argv[2];
  if (!stableParts(candidate)) {
    console.error("usage: node stable-gate-previous.mjs <candidate stable version>: prints the newest published stable with a DMG below it");
    process.exitCode = 64;
    return;
  }
  try {
    process.stdout.write(await findPreviousStable(candidate, githubPages(process.env.STABLE_GATE_REPO ?? "ardia-browser/ardia")));
  } catch (error) {
    console.error(`stable-gate-previous: ${error.message}`);
    process.exitCode = 1;
  }
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) await main();
