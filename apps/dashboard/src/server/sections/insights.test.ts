import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, test } from "node:test";
import { newestPair } from "./attention-signals.ts";
import { executiveInsights } from "./insights.ts";

const realFetch = globalThis.fetch;
const realWarn = console.warn;

function chReply(rows: unknown[][]) {
  return new Response(
    JSON.stringify({ meta: [], data: rows, statistics: { elapsed: 0.001, rows_read: rows.length, bytes_read: 8 } }),
    { status: 200, headers: { "Content-Type": "application/json" } },
  );
}

afterEach(() => {
  globalThis.fetch = realFetch;
  console.warn = realWarn;
});

test("executiveInsights ignores unshipped and draft 0.3.0 builds as latest stable", async () => {
  process.env.CLICKHOUSE_URL = "http://clickhouse.test:8123/";
  process.env.CLICKHOUSE_USER = "dashboard";
  process.env.CLICKHOUSE_PASSWORD = "secret";
  console.warn = () => {};

  const release = (tag: string, draft = false) => ({
    tag_name: tag,
    name: tag,
    published_at: draft ? null : "2026-12-20T00:00:00Z",
    prerelease: tag.includes("-nightly"),
    draft,
    html_url: `https://github.com/ardia-browser/ardia/releases/tag/${tag}`,
    assets: [],
  });

  globalThis.fetch = (async (input: string | URL | Request, init?: RequestInit) => {
    const url = new URL(input instanceof Request ? input.url : String(input));
    if (url.hostname === "api.github.com") {
      if (url.pathname.includes("/git/matching-refs/tags/v")) {
        return Response.json([{ ref: "refs/tags/v0.3.0" }, { ref: "refs/tags/v0.2.53" }, { ref: "refs/tags/v0.2.52" }]);
      }
      if (url.pathname.endsWith("/releases")) {
        const page = Number(url.searchParams.get("page") ?? "1");
        return Response.json(page === 1 ? [release("v0.3.0", true), release("v0.2.53"), release("v0.2.52")] : []);
      }
      if (url.pathname.endsWith("/stargazers/history")) return Response.json([]);
      return Response.json({ stargazers_count: 1, forks_count: 1, subscribers_count: 1, open_issues_count: 1, pushed_at: "" });
    }
    if (url.hostname === "github.com") {
      return new Response("", { status: 404 });
    }
    const sql = String(init?.body ?? "");
    if (sql.includes("LogAttributes['previous_session']")) {
      return chReply([
        ["0.3.0", 2, 60, 20, 2, 60],
        ["0.2.53", 120, 400, 4, 4, 400],
        ["0.2.52", 100, 350, 3, 3, 350],
        ["", 222, 810, 27, 9, 810],
      ]);
    }
    return chReply([]);
  }) as typeof fetch;

  const result = await executiveInsights("7d");
  assert.equal(result.pulse.latestVersion, "0.2.53");
  assert.equal(result.pulse.prevStableVersion, "0.2.52");
  const stability = result.insights.find((card) => card.category === "Stability");
  assert.ok(stability);
  assert.equal(stability.id, "stability-0.2.53");
  assert.equal(stability.tone, "positive");
});

test("attention newestPair excludes unshipped local dev versions and enforces cold-start user fallback", () => {
  const rows = [
    { version: "0.3.0", nightly: false, launches: 60, users: 2 },
    { version: "0.2.53", nightly: false, launches: 400, users: 120 },
    { version: "0.2.52", nightly: false, launches: 350, users: 100 },
  ];
  const pair = newestPair(rows, (r) => r.launches >= 30, ["0.2.53", "0.2.52"]);
  assert.equal(pair.newest?.version, "0.2.53");
  assert.equal(pair.previous?.version, "0.2.52");

  const coldStart = newestPair(rows, (r) => r.launches >= 30, []);
  assert.equal(coldStart.newest?.version, "0.2.53");
  assert.equal(coldStart.previous?.version, "0.2.52");

  const perfRows = [
    { version: "0.3.0", nightly: false, samples: 25 },
    { version: "0.2.53", nightly: false, samples: 50 },
    { version: "0.2.52", nightly: false, samples: 50 },
  ];
  const usersByVersion = new Map([
    ["0.3.0", 2],
    ["0.2.53", 120],
    ["0.2.52", 100],
  ]);
  const perfColdStart = newestPair(perfRows, (r) => r.samples >= 20, [], usersByVersion);
  assert.equal(perfColdStart.newest?.version, "0.2.53");
  assert.equal(perfColdStart.previous?.version, "0.2.52");
});

test("dashboard server modules use shared release version helpers instead of inline 0.x regexes", () => {
  const root = join(import.meta.dirname, "..");
  const offenders: string[] = [];
  const walk = (dir: string) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const full = join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.name.endsWith(".ts") && !entry.name.endsWith(".test.ts")) {
        if (/\/\^0\\\.\\d\+/.test(readFileSync(full, "utf8"))) offenders.push(full);
      }
    }
  };
  walk(root);
  assert.deepEqual(offenders, []);
});
