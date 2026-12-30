import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const generated = new Set(["node_modules", "dist", ".astro", ".local"]);
const retired = /(?:^|[^a-z0-9])(?:[a]rc|[d]ia)(?:browser)?(?![a-z0-9])|browser[\s.-]*company|\b[b]cny\b/i;

function* siteFiles(dir = "") {
  for (const entry of readdirSync(join(root, dir), { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory() && !generated.has(path)) yield* siteFiles(path);
    if (entry.isFile()) yield path;
  }
}

function mentionsRetiredBrowser(text) {
  return retired.test(text.replace(/([a-z])([A-Z])/g, "$1 $2"));
}

function withoutGeometry(path, text) {
  if (path.endsWith(".css")) return text.replace(/\b[a]rc by /g, "");
  if (!path.endsWith(".ts")) return text;
  return text
    .replace(/pen\.[a]rc\(|moonSky\.[a]rc\b|\$\{[a]rc\}/g, "")
    .replace(/(?:const|float) [a]rc = |\b(?:sin|cos)\([a]rc\)/g, "")
    .replace(/\* [a]rc\b|^\s*[a]rc,$/gm, "");
}

test("site paths and content stay free of retired browser references", () => {
  const hits = [];
  for (const path of siteFiles()) {
    const bytes = readFileSync(join(root, path));
    if (mentionsRetiredBrowser(path) || (!bytes.includes(0) && mentionsRetiredBrowser(withoutGeometry(path, bytes.toString())))) hits.push(path);
  }
  assert.deepEqual(hits, []);
});

test("each release video has a clip and poster on the site", () => {
  const notes = join(root, "src/content/release-notes");
  const assets = new Set(readdirSync(join(root, "public/release-videos")));
  for (const name of readdirSync(notes).filter((name) => name.endsWith(".md"))) {
    const video = readFileSync(join(notes, name), "utf8").match(/^video: (.+)$/m)?.[1];
    if (!video) continue;
    for (const ext of ["mp4", "jpg"]) assert.ok(assets.has(`${video}.${ext}`), `${name} needs ${video}.${ext}`);
  }
});

test("permanent redirects never send visitors to retired pages", () => {
  const nginx = readFileSync(join(root, "../../infra/site/nginx.conf"), "utf8");
  for (const [, target] of nginx.matchAll(/\breturn 301 (\S+);/g)) {
    assert.equal(mentionsRetiredBrowser(target), false, target);
  }
});

test("benchmark refreshes report only completed runs and start full reruns with fresh samples", () => {
  const guide = readFileSync(join(root, "../../scripts/perf/vs-browsers.md"), "utf8").replace(/\\\n\s*/g, " ");
  const runs = [...guide.matchAll(/node scripts\/perf\/desktop\/xbench\.mjs run (.+)\nnode scripts\/perf\/desktop\/xbench\.mjs report /g)];
  assert.equal(runs.length, 2);
  for (const [, run] of runs) assert.match(run, /&&$/);
  assert.match(guide, /OUT=\$\(mktemp -d .+\) &&\nnode .+ run --out "\$OUT"/);
});

test("the documented full benchmark refresh measures the published browsers", () => {
  const guide = readFileSync(join(root, "../../scripts/perf/vs-browsers.md"), "utf8");
  const bench = JSON.parse(readFileSync(join(root, "src/data/bench.json"), "utf8"));
  const commands = guide.matchAll(/xbench\.mjs (?:run|report|clean) .*?--browsers (\S+,\S+)/g);
  const lists = Array.from(commands, ([, list]) => list.split(",").map((name) => name.replace(/-bg$/, "")).sort());
  assert.equal(lists.length, 3);
  for (const browsers of lists) assert.deepEqual(browsers, Object.keys(bench.browsers).sort());
});
