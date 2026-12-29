import assert from "node:assert/strict";
import { test } from "node:test";
import { testFolder } from "../../lib/test-folder.mjs";

const home = testFolder("ardia-stats-");
process.env.HOME = home;
process.env.USERPROFILE = home;
process.env.GH_TOKEN = "test";
const { github, releaseDownloads } = await import("./github.mjs");

const ENGINES = Array.from({ length: 250 }, (_, i) => `engine-${i}`);
const TAGS = [...ENGINES, "v0.2.54-nightly.1", "v0.2.53", "android-v0.1.0", "nightly", "v0.2.52"];
const downloads = (tag) => (tag.startsWith("v") ? 10 : 1);
const reply = (body, status = 200) => ({ ok: status === 200, status, json: async () => body, text: async () => JSON.stringify(body) });

function fakeGitHub(failingPage) {
  return async (url, options) => {
    if (url.includes("/traffic/")) return reply(null);
    if (!url.endsWith("/graphql")) {
      const query = new URL(url).searchParams;
      const page = Number(query.get("page") ?? 1);
      const size = Number(query.get("per_page"));
      if (page === failingPage) return reply({ message: "no" }, 502);
      return reply(TAGS.slice((page - 1) * size, page * size).map((tag) => ({ tag_name: tag, published_at: "2026-12-01", draft: false, prerelease: tag.includes("nightly"), assets: ["Ardia.dmg", "Ardia.zip"].map((name) => ({ name, download_count: downloads(tag) })) })));
    }
    assert.doesNotMatch(options.body, /releases\(/, "GitHub refuses a GraphQL query over this many release assets");
    return reply({ data: { repository: { stargazerCount: 1, forkCount: 1, issues: { totalCount: 1 }, stargazers: { edges: [] } } } });
  };
}

test("release downloads cover app releases behind pages of engine builds", async (t) => {
  t.mock.method(globalThis, "fetch", fakeGitHub());
  assert.deepEqual((await releaseDownloads()).map((r) => r.version), ["0.2.54-nightly.1", "0.2.53", "nightly", "0.2.52"]);
});

test("a release page that fails is an error, not a shorter list", async (t) => {
  t.mock.method(globalThis, "fetch", fakeGitHub(3));
  await assert.rejects(releaseDownloads(), /GitHub: 502/);
});

test("the report's totals and latest version count app releases only", async (t) => {
  t.mock.method(globalThis, "fetch", fakeGitHub());
  const report = await github({ now: Date.now(), since: 0 });
  assert.equal(report.dmg, 31);
  assert.equal(report.zips, 31);
  assert.equal(report.latest.version, "0.2.53");
});
