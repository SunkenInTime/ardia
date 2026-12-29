import { test } from "node:test";
import assert from "node:assert/strict";
import { STORES, call, envelope, harness, itemId, signUp } from "./support.ts";
import type { Harness } from "./support.ts";

async function put(h: Harness, token: string, n: number, expectedVersion: number, fill = 7) {
  return call(h, "PUT", `/api/v1/vault/items/${itemId(n)}`, { kind: "login", expectedVersion, data: envelope(fill) }, token);
}

for (const store of STORES) {
  test(`${store}: the vault key is write-once at version 1 and a second write gets 409 with the stored key`, async () => {
    const h = await harness(store);
    const { token } = await signUp(h, "k@example.com");
    assert.equal((await call(h, "GET", "/api/v1/vault/key", undefined, token)).status, 404);
    const created = await call(h, "PUT", "/api/v1/vault/key", { expectedKeyVersion: 0, wrappedKey: envelope(1, 60) }, token);
    assert.deepEqual(created.body, { keyVersion: 1 });
    const stale = await call(h, "PUT", "/api/v1/vault/key", { expectedKeyVersion: 0, wrappedKey: envelope(2, 60) }, token);
    assert.equal(stale.status, 409);
    assert.equal(stale.body.current.keyVersion, 1);
    assert.equal(stale.body.current.wrappedKey, envelope(1, 60));
    const rotated = await call(h, "PUT", "/api/v1/vault/key", { expectedKeyVersion: 1, wrappedKey: envelope(3, 60) }, token);
    assert.equal(rotated.status, 409);
    assert.deepEqual(rotated.body.current, { keyVersion: 1, wrappedKey: envelope(1, 60) });
    const read = await call(h, "GET", "/api/v1/vault/key", undefined, token);
    assert.equal(read.body.keyVersion, 1);
    assert.equal(read.body.wrappedKey, envelope(1, 60));
    assert.equal(read.body.kdf.algorithm, "pbkdf2-sha256");
    await h.close();
  });

  test(`${store}: wrapped keys and item envelopes must look like versioned base64url ciphertext`, async () => {
    const h = await harness(store);
    const { token } = await signUp(h, "v@example.com");
    const plaintextKey = await call(h, "PUT", "/api/v1/vault/key", { expectedKeyVersion: 0, wrappedKey: "my-master-password-is-hunter2-and-this-is-it" }, token);
    assert.equal(plaintextKey.status, 400);
    const shortKey = await call(h, "PUT", "/api/v1/vault/key", { expectedKeyVersion: 0, wrappedKey: envelope(1, 20) }, token);
    assert.equal(shortKey.status, 400);
    const json = await call(h, "PUT", `/api/v1/vault/items/${itemId(1)}`, { kind: "login", expectedVersion: 0, data: JSON.stringify({ password: "hunter2" }) }, token);
    assert.equal(json.status, 400);
    const wrongVersion = Buffer.alloc(64, 7);
    wrongVersion[0] = 9;
    const unknown = await call(h, "PUT", `/api/v1/vault/items/${itemId(1)}`, { kind: "login", expectedVersion: 0, data: wrongVersion.toString("base64url") }, token);
    assert.equal(unknown.status, 400);
    const oversize = await call(h, "PUT", `/api/v1/vault/items/${itemId(1)}`, { kind: "login", expectedVersion: 0, data: envelope(7, 80_000) }, token);
    assert.equal(oversize.status, 400);
    const badKind = await call(h, "PUT", `/api/v1/vault/items/${itemId(1)}`, { kind: "wallet", expectedVersion: 0, data: envelope() }, token);
    assert.equal(badKind.status, 400);
    const extra = await call(h, "PUT", `/api/v1/vault/items/${itemId(1)}`, { kind: "login", expectedVersion: 0, data: envelope(), title: "Bank" }, token);
    assert.equal(extra.status, 400);
    const badId = await call(h, "PUT", "/api/v1/vault/items/short", { kind: "login", expectedVersion: 0, data: envelope() }, token);
    assert.equal(badId.status, 400);
    const malformed = await call(h, "POST", "/api/v1/vault/sync", "{not json", token);
    assert.equal(malformed.status, 400);
    assert.equal((await call(h, "GET", "/api/v1/vault/items", undefined, token)).body.items.length, 0);
    await h.close();
  });

  test(`${store}: an upsert from a stale version gets 409 with the server's envelope`, async () => {
    const h = await harness(store);
    const { token } = await signUp(h, "c@example.com");
    const first = await put(h, token, 1, 0, 1);
    assert.equal(first.body.item.version, 1);
    assert.equal(first.body.item.revision, 1);
    const second = await put(h, token, 1, 1, 2);
    assert.equal(second.body.item.version, 2);
    const stale = await put(h, token, 1, 1, 3);
    assert.equal(stale.status, 409);
    assert.equal(stale.body.conflicts[0].version, 2);
    assert.equal(stale.body.conflicts[0].data, envelope(2));
    const missing = await put(h, token, 2, 4);
    assert.equal(missing.status, 409);
    assert.deepEqual(missing.body.missing, [itemId(2)]);
    const changeKind = await call(h, "PUT", `/api/v1/vault/items/${itemId(1)}`, { kind: "note", expectedVersion: 2, data: envelope() }, token);
    assert.equal(changeKind.status, 409);
    assert.equal(changeKind.body.conflicts[0].kind, "login");
    assert.equal(changeKind.body.conflicts[0].version, 2);
    await h.close();
  });

  test(`${store}: delete stores the client's sealed tombstone other devices pull, and checks the version`, async () => {
    const h = await harness(store);
    const { token } = await signUp(h, "d@example.com");
    await put(h, token, 1, 0);
    const tombstone = envelope(4);
    assert.equal((await call(h, "DELETE", `/api/v1/vault/items/${itemId(1)}`, { version: 0, data: tombstone }, token)).status, 409);
    assert.equal((await call(h, "DELETE", `/api/v1/vault/items/${itemId(1)}`, { version: 1 }, token)).status, 400);
    assert.equal((await call(h, "DELETE", `/api/v1/vault/items/${itemId(1)}`, { version: 1, data: null }, token)).status, 400);
    const deleted = await call(h, "DELETE", `/api/v1/vault/items/${itemId(1)}`, { version: 1, data: tombstone }, token);
    assert.equal(deleted.status, 200);
    assert.deepEqual({ ...deleted.body.item, updatedAt: "" }, { id: itemId(1), kind: "login", version: 2, revision: 2, deleted: true, data: tombstone, updatedAt: "" });
    const pulled = await call(h, "GET", "/api/v1/vault/items?since=1", undefined, token);
    assert.equal(pulled.body.items.length, 1);
    assert.equal(pulled.body.items[0].deleted, true);
    assert.equal(pulled.body.items[0].data, tombstone);
    const unsealed = await call(h, "POST", "/api/v1/vault/sync", { since: 0, changes: [{ id: itemId(1), kind: "login", expectedVersion: 2, data: null, deleted: true }] }, token);
    assert.equal(unsealed.status, 400);
    assert.equal((await call(h, "DELETE", `/api/v1/vault/items/${itemId(9)}`, { version: 0, data: tombstone }, token)).status, 404);
    const revived = await put(h, token, 1, 2, 5);
    assert.equal(revived.body.item.version, 3);
    assert.equal(revived.body.item.deleted, false);
    await h.close();
  });

  test(`${store}: delta pulls page by revision with nextRevision and hasMore`, async () => {
    const h = await harness(store);
    const { token } = await signUp(h, "p@example.com");
    for (let n = 1; n <= 5; n++) await put(h, token, n, 0, n);
    await put(h, token, 2, 1, 9);
    const first = await call(h, "GET", "/api/v1/vault/items?since=0&limit=2", undefined, token);
    assert.deepEqual(
      first.body.items.map((item: { id: string }) => item.id),
      [itemId(1), itemId(3)],
    );
    assert.equal(first.body.nextRevision, 3);
    assert.equal(first.body.hasMore, true);
    const second = await call(h, "GET", `/api/v1/vault/items?since=${first.body.nextRevision}&limit=10`, undefined, token);
    assert.deepEqual(
      second.body.items.map((item: { id: string; revision: number }) => [item.id, item.revision]),
      [
        [itemId(4), 4],
        [itemId(5), 5],
        [itemId(2), 6],
      ],
    );
    assert.equal(second.body.hasMore, false);
    const empty = await call(h, "GET", "/api/v1/vault/items?since=6", undefined, token);
    assert.deepEqual(empty.body, { items: [], nextRevision: 6, hasMore: false });
    assert.equal((await call(h, "GET", "/api/v1/vault/items?limit=0", undefined, token)).status, 400);
    assert.equal((await call(h, "GET", "/api/v1/vault/items?limit=501", undefined, token)).status, 400);
    assert.equal((await call(h, "GET", "/api/v1/vault/items?since=-1", undefined, token)).status, 400);
    await h.close();
  });

  test(`${store}: batch sync applies every change atomically or none of them`, async () => {
    const h = await harness(store);
    const { token } = await signUp(h, "b@example.com");
    await put(h, token, 1, 0, 1);
    const changes = [
      { id: itemId(2), kind: "note", expectedVersion: 0, data: envelope(2) },
      { id: itemId(1), kind: "login", expectedVersion: 0, data: envelope(3) },
    ];
    const refused = await call(h, "POST", "/api/v1/vault/sync", { since: 0, changes }, token);
    assert.equal(refused.status, 409);
    assert.equal(refused.body.conflicts[0].id, itemId(1));
    const after = await call(h, "GET", "/api/v1/vault/items?since=0", undefined, token);
    assert.deepEqual(
      after.body.items.map((item: { id: string }) => item.id),
      [itemId(1)],
    );
    changes[1].expectedVersion = 1;
    const accepted = await call(h, "POST", "/api/v1/vault/sync", { since: 1, changes }, token);
    assert.equal(accepted.status, 200);
    assert.deepEqual(
      accepted.body.applied.map((item: { id: string; revision: number }) => [item.id, item.revision]),
      [
        [itemId(2), 2],
        [itemId(1), 3],
      ],
    );
    assert.equal(accepted.body.nextRevision, 3);
    assert.equal(accepted.body.items.length, 2);
    const twice = await call(h, "POST", "/api/v1/vault/sync", { since: 0, changes: [changes[0], changes[0]] }, token);
    assert.equal(twice.status, 400);
    const tooMany = Array.from({ length: 101 }, (_, n) => ({ id: itemId(100 + n), kind: "note", expectedVersion: 0, data: envelope() }));
    assert.equal((await call(h, "POST", "/api/v1/vault/sync", { since: 0, changes: tooMany }, token)).status, 400);
    await h.close();
  });

  test(`${store}: users never see, overwrite or delete each other's items`, async () => {
    const h = await harness(store);
    const alice = await signUp(h, "alice@example.com");
    const bob = await signUp(h, "bob@example.com");
    await put(h, alice.token, 1, 0, 1);
    assert.deepEqual((await call(h, "GET", "/api/v1/vault/items?since=0", undefined, bob.token)).body.items, []);
    const overwrite = await put(h, bob.token, 1, 1, 6);
    assert.equal(overwrite.status, 409);
    assert.deepEqual(overwrite.body.missing, [itemId(1)]);
    assert.equal((await call(h, "DELETE", `/api/v1/vault/items/${itemId(1)}`, { version: 1, data: envelope(4) }, bob.token)).status, 404);
    const own = await put(h, bob.token, 1, 0, 6);
    assert.equal(own.body.item.revision, 1);
    const alices = await call(h, "GET", "/api/v1/vault/items?since=0", undefined, alice.token);
    assert.equal(alices.body.items[0].data, envelope(1));
    assert.equal((await call(h, "GET", "/api/v1/vault/key", undefined, bob.token)).status, 404);
    await h.close();
  });

  test(`${store}: concurrent writes from two devices never reuse a revision`, async () => {
    const h = await harness(store);
    const { token } = await signUp(h, "r@example.com");
    const writes = Array.from({ length: 8 }, (_, n) => put(h, token, n + 1, 0, n + 1));
    const answers = await Promise.all(writes);
    const revisions = answers.map((answer) => answer.body.item.revision).sort((a: number, b: number) => a - b);
    assert.deepEqual(revisions, [1, 2, 3, 4, 5, 6, 7, 8]);
    await h.close();
  });

  test(`${store}: every response carries no-store and nosniff, and healthz is a liveness check that never touches the database`, async () => {
    const h = await harness(store);
    const { token } = await signUp(h, "h@example.com");
    for (const answer of [await call(h, "GET", "/healthz"), await call(h, "GET", "/api/v1/vault/items", undefined, token), await call(h, "GET", "/api/v1/vault/key"), await call(h, "GET", "/nope")]) {
      assert.equal(answer.headers.get("cache-control"), "no-store");
      assert.equal(answer.headers.get("x-content-type-options"), "nosniff");
      assert.equal(answer.headers.get("x-frame-options"), "DENY");
    }
    assert.equal((await call(h, "GET", "/nope")).status, 404);
    const before = h.pool?.queries.length ?? 0;
    assert.deepEqual((await call(h, "GET", "/healthz")).body, { ok: true });
    assert.equal(h.pool?.queries.length ?? 0, before);
    await h.close();
  });

  test(`${store}: bodies over 2 MB get 413 and CORS answers only allow-listed origins`, async () => {
    const h = await harness(store);
    const { token } = await signUp(h, "s@example.com");
    const huge = await call(h, "POST", "/api/v1/vault/sync", JSON.stringify({ since: 0, changes: [], pad: "x".repeat(2 * 1024 * 1024) }), token);
    assert.equal(huge.status, 413);
    const allowed = await call(h, "OPTIONS", "/api/v1/vault/items", undefined, undefined, { origin: "https://allowed.example" });
    assert.equal(allowed.status, 204);
    assert.equal(allowed.headers.get("access-control-allow-origin"), "https://allowed.example");
    const denied = await call(h, "OPTIONS", "/api/v1/vault/items", undefined, undefined, { origin: "https://evil.example" });
    assert.equal(denied.status, 403);
    assert.equal(denied.headers.get("access-control-allow-origin"), null);
    const read = await call(h, "GET", "/api/v1/vault/items", undefined, token, { origin: "https://evil.example" });
    assert.equal(read.headers.get("access-control-allow-origin"), null);
    await h.close();
  });

  test(`${store}: per-user and per-address rate limits answer 429 with retry-after`, async () => {
    const h = await harness(store, { perUserPerMinute: 3, perIpPerMinute: 1000 });
    const { token } = await signUp(h, "l@example.com");
    for (let n = 0; n < 3; n++) assert.equal((await call(h, "GET", "/api/v1/vault/items", undefined, token)).status, 200);
    const limited = await call(h, "GET", "/api/v1/vault/items", undefined, token);
    assert.equal(limited.status, 429);
    assert.ok(Number(limited.headers.get("retry-after")) > 0);
    h.clock.now += 61_000;
    assert.equal((await call(h, "GET", "/api/v1/vault/items", undefined, token)).status, 200);
    const tight = await harness(store, { perIpPerMinute: 2 });
    const prelogin = { email: "l@example.com" };
    assert.equal((await call(tight, "POST", "/api/v1/prelogin", prelogin, undefined, {}, "203.0.113.9")).status, 200);
    assert.equal((await call(tight, "POST", "/api/v1/prelogin", prelogin, undefined, {}, "203.0.113.9")).status, 200);
    assert.equal((await call(tight, "POST", "/api/v1/prelogin", prelogin, undefined, {}, "203.0.113.9")).status, 429);
    assert.equal((await call(tight, "POST", "/api/v1/prelogin", prelogin, undefined, {}, "203.0.113.10")).status, 200);
    await h.close();
    await tight.close();
  });
}

test("postgres: a full batch is written with one statement, in request order", async () => {
  const h = await harness("postgres");
  const { token } = await signUp(h, "batch@example.com");
  const pool = h.pool as NonNullable<Harness["pool"]>;
  await put(h, token, 60, 0, 1);
  const ids = Array.from({ length: 100 }, (_, n) => 100 - n);
  const changes = ids.map((n) => ({ id: itemId(n), kind: n === 60 ? "login" : "note", expectedVersion: n === 60 ? 1 : 0, data: envelope(n % 9) }));
  pool.queries.length = 0;
  const pushed = await call(h, "POST", "/api/v1/vault/sync", { since: 1, changes }, token);
  assert.equal(pushed.status, 200);
  assert.equal(pool.queries.filter((sql) => /INSERT INTO vault_items/.test(sql)).length, 1);
  assert.deepEqual(
    pushed.body.applied.map((item: { id: string; version: number; revision: number; data: string }) => [item.id, item.version, item.revision, item.data]),
    ids.map((n, at) => [itemId(n), n === 60 ? 2 : 1, at + 2, envelope(n % 9)]),
  );
  assert.equal(pushed.body.nextRevision, 101);
  await h.close();
});

test("postgres: every vault query is scoped to the signed-in user", async () => {
  const h = await harness("postgres");
  const { token } = await signUp(h, "q@example.com");
  const pool = h.pool as NonNullable<Harness["pool"]>;
  pool.queries.length = 0;
  await call(h, "PUT", "/api/v1/vault/key", { expectedKeyVersion: 0, wrappedKey: envelope(1, 60) }, token);
  await put(h, token, 1, 0);
  await call(h, "GET", "/api/v1/vault/items?since=0", undefined, token);
  await call(h, "POST", "/api/v1/vault/sync", { since: 0, changes: [] }, token);
  await call(h, "GET", "/api/v1/vault/key", undefined, token);
  const vaultQueries = pool.queries.filter((sql) => /\bvault_(items|keys|cursors|audit_events)\b/.test(sql));
  assert.ok(vaultQueries.length >= 6);
  for (const sql of vaultQueries) assert.match(sql, /user_id = \$1|VALUES \(\$1/, sql);
  await h.close();
});
