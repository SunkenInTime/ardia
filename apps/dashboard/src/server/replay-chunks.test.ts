import assert from "node:assert/strict";
import { once } from "node:events";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { test, type TestContext } from "node:test";
import { gzipSync } from "node:zlib";
import { loadChunks } from "./replays.ts";

const SESSION = "00000000-0000-4000-8000-000000000001";

async function storage(t: TestContext, chunks: Map<string, Buffer>) {
  const load = { now: 0, most: 0, fetched: 0 };
  const server = createServer(async (req, res) => {
    const [day, session, name] = new URL(req.url ?? "/", "http://localhost").pathname.split("/").filter(Boolean);
    if (session !== SESSION) return void res.writeHead(404).end();
    if (!name) {
      const names = [...chunks.keys()].filter((key) => key.startsWith(`${day}/`));
      return void res.end(JSON.stringify({ Entries: names.map((key) => ({ FullPath: `/${key}` })) }));
    }
    load.most = Math.max(load.most, ++load.now);
    load.fetched++;
    await new Promise((done) => setImmediate(done));
    load.now--;
    res.end(chunks.get(`${day}/${name}`));
  }).listen(0, "127.0.0.1");
  await once(server, "listening");
  const before = { url: process.env.REPLAYS_URL, token: process.env.REPLAYS_TOKEN };
  process.env.REPLAYS_URL = `http://127.0.0.1:${(server.address() as AddressInfo).port}/`;
  process.env.REPLAYS_TOKEN = "test";
  t.after(() => {
    server.closeAllConnections();
    server.close();
    for (const [key, value] of [["REPLAYS_URL", before.url], ["REPLAYS_TOKEN", before.token]] as const) {
      if (value === undefined) delete process.env[key];
      else process.env[key] = value;
    }
  });
  return load;
}

const chunk = (seq: number) => gzipSync(JSON.stringify({ events: [{ timestamp: seq * 10, seq }] }));

test("a long replay loads several chunks at once and keeps their order", async (t) => {
  const chunks = new Map(Array.from({ length: 60 }, (_, seq) => [`2026-12-0${seq < 30 ? 1 : 2}/${seq}.json.gz`, chunk(seq)]));
  const load = await storage(t, chunks);
  const found = await loadChunks(SESSION, ["2026-12-01", "2026-12-02", "2026-12-03"], AbortSignal.timeout(20_000));
  assert.deepEqual(found.events.map((event) => event.timestamp), Array.from({ length: 60 }, (_, seq) => seq * 10));
  assert.deepEqual([found.chunks, found.loadedChunks, found.truncated], [60, 60, false]);
  assert.equal(load.fetched, 60);
  assert.ok(load.most <= 6);
});

test("loading stops at the first chunk that is too large", async (t) => {
  const chunks = new Map(Array.from({ length: 30 }, (_, seq) => [`2026-12-01/${seq}.json`, Buffer.from(JSON.stringify({ events: [{ timestamp: seq }] }))]));
  chunks.set("2026-12-01/4.json", Buffer.alloc(5 * 1024 * 1024, 32));
  const load = await storage(t, chunks);
  const found = await loadChunks(SESSION, ["2026-12-01"], AbortSignal.timeout(20_000));
  assert.deepEqual([found.events.length, found.loadedChunks, found.truncated], [4, 4, true]);
  assert.ok(load.fetched < 30);
});
