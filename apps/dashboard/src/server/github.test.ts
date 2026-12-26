import assert from "node:assert/strict";
import { afterEach, test } from "node:test";
import { github } from "./github.ts";

const realFetch = globalThis.fetch;

afterEach(() => {
  globalThis.fetch = realFetch;
});

const release = (tag: string, downloads = 0) => ({
  tag_name: tag,
  name: tag,
  published_at: "2026-11-01T00:00:00Z",
  prerelease: tag !== "v0.2.52",
  draft: false,
  html_url: "",
  assets: [{ name: "Ardia.dmg", download_count: downloads }],
});
const engines = (page: number) => Array.from({ length: 100 }, (_, i) => release(`engine-${page}-${i}`, 1000));

function serve(pages: ReturnType<typeof release>[][], brokenPage = 0) {
  globalThis.fetch = (async (input: string | URL | Request) => {
    const url = new URL(String(input instanceof Request ? input.url : input));
    if (url.pathname.endsWith("/stargazers/history")) return Response.json([]);
    if (!url.pathname.endsWith("/releases")) return Response.json({ stargazers_count: 1, forks_count: 1, subscribers_count: 1, open_issues_count: 1, pushed_at: "" });
    const page = Number(url.searchParams.get("page"));
    return page === brokenPage ? new Response("", { status: 502 }) : Response.json(pages[page - 1] ?? []);
  }) as typeof fetch;
}

test("app releases behind pages of engine builds are found, and a page that fails is reported", async (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: Date.parse("2026-12-01T00:00:00Z") });
  const pages = [engines(1), engines(2), engines(3), engines(4), [release("windows-engine-1", 5), release("v0.2.52", 7), release("v0.2.52-nightly.1", 3), release("nightly", 2), release("android-v0.2.52", 4)]];

  serve(pages, 5);
  await assert.rejects(github(), /GitHub 502/);

  serve(pages);
  const loaded = await github();
  assert.deepEqual(loaded.releases.map((r) => [r.tag, r.version, r.dmg]), [["v0.2.52", "0.2.52", 7], ["v0.2.52-nightly.1", "0.2.52-nightly.1", 3], ["nightly", "nightly", 2]]);
  assert.equal(loaded.error, null);

  t.mock.timers.tick(11 * 60_000);
  serve(pages, 2);
  const stale = await github();
  assert.equal(stale.releases.length, 3);
  assert.match(stale.error ?? "", /GitHub 502/);
});
