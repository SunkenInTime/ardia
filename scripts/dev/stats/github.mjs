import { execFile } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { promisify } from "node:util";
import { REPO } from "../../lib/repo.mjs";

const TRAFFIC_CACHE = join(homedir(), ".cache/ardia/github-traffic.json");
const RELEASES_CACHE = join(homedir(), ".cache/ardia/github-releases.json");

export function readCache(file) {
  try {
    return existsSync(file) ? JSON.parse(readFileSync(file, "utf8")) : null;
  } catch {
    return null;
  }
}

export const downloadsOf = (assets, ext) => assets.find((a) => a.name.endsWith(ext))?.downloads ?? 0;

const APP_TAG = /^(?:nightly|v?\d+\.\d+\.\d+(?:-[\w.]+)?)$/;
const PAGE_SIZE = 100;
const PAGES_AT_ONCE = 4;

async function releasePage(page, headers) {
  const res = await fetch(`https://api.github.com/repos/${REPO}/releases?per_page=${PAGE_SIZE}&page=${page}`, { headers });
  if (!res.ok) throw new Error(`GitHub: ${res.status} ${await res.text()}`);
  const batch = await res.json();
  const releases = batch
    .filter((release) => APP_TAG.test(release.tag_name))
    .map((release) => ({
      version: release.tag_name.replace(/^v/, ""),
      published: release.published_at ?? "",
      stable: !release.draft && !release.prerelease,
      assets: release.assets.map((a) => ({ name: a.name, downloads: a.download_count })),
    }));
  return { releases, last: batch.length < PAGE_SIZE };
}

async function allReleases(headers) {
  const releases = [];
  const seen = new Set();
  for (let first = 1; ; first += PAGES_AT_ONCE) {
    const pages = await Promise.all(Array.from({ length: PAGES_AT_ONCE }, (_, i) => releasePage(first + i, headers)));
    for (const release of pages.flatMap((page) => page.releases)) {
      if (seen.has(release.version)) continue;
      seen.add(release.version);
      releases.push(release);
    }
    if (pages.some((page) => page.last)) return releases;
  }
}

export function releaseDownloads() {
  const token = process.env.GH_TOKEN;
  return allReleases({ Accept: "application/vnd.github+json", ...(token ? { Authorization: `Bearer ${token}` } : {}) });
}

const REPO_QUERY = `{ repository(owner: "${REPO.split("/")[0]}", name: "${REPO.split("/")[1]}") { stargazerCount forkCount issues(states: OPEN) { totalCount }
  stargazers(last: 100) { edges { starredAt } } } }`;

export async function github({ now, since }) {
  const token = process.env.GH_TOKEN ?? (await promisify(execFile)("gh", ["auth", "token"])).stdout.trim();
  const headers = { Authorization: `Bearer ${token}`, Accept: "application/vnd.github+json" };
  const graphql = async (query) => {
    const res = await fetch("https://api.github.com/graphql", { method: "POST", headers, body: JSON.stringify({ query }) });
    const body = await res.json();
    if (!res.ok || body.errors) throw new Error(`GitHub GraphQL: ${res.status} ${JSON.stringify(body.errors ?? body).slice(0, 160)}`);
    return body.data.repository;
  };
  const rest = (path) => fetch(`https://api.github.com/repos/${REPO}/${path}`, { headers }).then((r) => (r.ok ? r.json() : null));
  const cachedFor = async (file, maxAge, load) => {
    const cached = readCache(file);
    if (cached && now - cached.at < maxAge) return cached;
    const fresh = load().then((value) => {
      const entry = { ...value, at: Date.now() };
      mkdirSync(dirname(file), { recursive: true });
      writeFileSync(file, JSON.stringify(entry));
      return entry;
    });
    if (!cached) return fresh;
    return Promise.race([fresh.catch(() => cached), new Promise((resolve) => setTimeout(resolve, 800, cached))]);
  };
  const [repo, newest, all, { views, referrers }] = await Promise.all([
    graphql(REPO_QUERY),
    releasePage(1, headers),
    cachedFor(RELEASES_CACHE, 3600e3, async () => ({ releases: await allReleases(headers) })),
    cachedFor(TRAFFIC_CACHE, 3600e3, async () => {
      const [views, referrers] = await Promise.all([rest("traffic/views"), rest("traffic/popular/referrers")]);
      return { views, referrers };
    }),
  ]);
  const fresh = new Set(newest.releases.map((r) => r.version));
  const releases = [...newest.releases, ...all.releases.filter((r) => !fresh.has(r.version))];
  const starTimes = repo.stargazers.edges.map((e) => Date.parse(e.starredAt));
  const latest = releases.find((r) => r.stable);
  return {
    stars: repo.stargazerCount,
    starsInWindow: starTimes.filter((t) => t >= since).length,
    stars24h: starTimes.filter((t) => t >= now - 864e5).length,
    forks: repo.forkCount,
    openIssues: repo.issues.totalCount,
    dmg: releases.reduce((sum, r) => sum + downloadsOf(r.assets, ".dmg"), 0),
    zips: releases.reduce((sum, r) => sum + downloadsOf(r.assets, ".zip"), 0),
    latest: latest && { version: latest.version, dmg: downloadsOf(latest.assets, ".dmg"), zip: downloadsOf(latest.assets, ".zip"), published: latest.published },
    views: views && { count: views.count, uniques: views.uniques },
    referrers: (referrers ?? []).slice(0, 3).map((r) => [r.referrer, r.uniques]),
  };
}
