import assert from "node:assert/strict";
import { test } from "node:test";

import type { Login, Note } from "../src/items.ts";
import { MAX_BATCH_BYTES, apply, batches, syncNow } from "../src/sync.ts";
import type { Resolution } from "../src/sync.ts";
import { LockedError, STATE_KEY } from "../src/vault.ts";
import type { LocalState } from "../src/vault.ts";
import { PASSWORD, device, gatedBackend, login, reshape, tamper } from "./devices.ts";
import { FakeServer, SERVER_MAX_BATCH, SERVER_MAX_BODY } from "./fakeServer.ts";
import { clock } from "./helpers.ts";

test("locking while a winning local edit is resealed keeps the acknowledged copy, so the edit still lands", async () => {
  const server = new FakeServer();
  const gate = gatedBackend();
  const time = clock();
  const a = await device(server, "rebase-lock@example.com", true, time, gate.backend);
  const item = await a.vault.save("login", login("Bank", "v1"));
  await syncNow(a.vault, a.api);
  const b = await device(server, "rebase-lock@example.com", false, time);
  await syncNow(b.vault, b.api);
  time.advance(1000);
  await b.vault.save("login", login("Bank", "from-b"), item.id);
  await syncNow(b.vault, b.api);
  time.advance(1000);
  await a.vault.save("login", login("Bank", "newer-on-a"), item.id);
  const queued = { ...a.vault.state.pending[item.id] };
  gate.hold("seal");
  const syncing = syncNow(a.vault, a.api);
  const held = await gate.next("seal");
  a.vault.lock();
  held.release();
  await assert.rejects(syncing, LockedError);
  assert.equal(a.vault.state.envelopes[item.id].version, 1);
  assert.deepEqual(a.vault.state.pending[item.id], queued);
  assert.equal((a.storage.data.get(STATE_KEY) as LocalState).envelopes[item.id].version, 1);
  await a.vault.unlock(PASSWORD);
  await syncNow(a.vault, a.api);
  assert.deepEqual(a.vault.state.pending, {});
  assert.equal(server.user("rebase-lock@example.com").items.get(item.id)?.version, 3);
  await syncNow(b.vault, b.api);
  assert.equal((b.vault.items.get(item.id)?.data as Login).password, "newer-on-a");
});

test("an equal-version conflict on retry rebases instead of stranding the queue", async () => {
  const server = new FakeServer();
  const time = clock();
  const a = await device(server, "equal@example.com", true, time);
  const item = await a.vault.save("login", login("Bank", "v1"));
  await syncNow(a.vault, a.api);
  const b = await device(server, "equal@example.com", false, time);
  await syncNow(b.vault, b.api);
  time.advance(1000);
  await b.vault.save("login", login("Bank", "from-b"), item.id);
  await syncNow(b.vault, b.api);
  time.advance(1000);
  await a.vault.save("login", login("Bank", "newer-on-a"), item.id);
  const remote = server.user("equal@example.com").items.get(item.id)!;
  a.vault.state = { ...a.vault.state, envelopes: { ...a.vault.state.envelopes, [item.id]: { ...remote } }, cursor: remote.revision };
  await syncNow(a.vault, a.api);
  assert.deepEqual(a.vault.state.pending, {});
  assert.equal((server.user("equal@example.com").items.get(item.id)?.version), 3);
});

test("a 409 with truncated conflict bodies pulls the rest and settles every queued edit", async () => {
  const server = new FakeServer();
  const time = clock();
  const email = "truncated@example.com";
  const a = await device(server, email, true, time);
  const ids: string[] = [];
  for (let n = 0; n < 6; n++) ids.push((await a.vault.save("login", login(`Site ${n}`, "v1"))).id);
  await syncNow(a.vault, a.api);
  const b = await device(server, email, false, time);
  await syncNow(b.vault, b.api);
  time.advance(1000);
  for (const id of ids) await a.vault.save("login", login("Mine", "older-on-a"), id);
  time.advance(1000);
  for (const id of ids) await b.vault.save("login", login("Theirs", "newer-on-b"), id);
  server.conflictBudget = 1;
  server.beforeReply = async (path) => {
    if (path !== "/api/v1/vault/items") return;
    server.beforeReply = null;
    await syncNow(b.vault, b.api);
  };
  const report = await syncNow(a.vault, a.api);
  assert.ok(server.seen.some((entry) => entry.path === "/api/v1/vault/sync" && JSON.parse(entry.body).changes.length === 6));
  assert.deepEqual(a.vault.state.pending, {});
  assert.equal(report.resolutions.filter((resolution) => resolution.kept === "remote").length, 6);
  for (const id of ids) assert.equal((a.vault.items.get(id)?.data as Login).password, "newer-on-b");
});

async function clashed(email: string) {
  const server = new FakeServer();
  const gate = gatedBackend();
  const time = clock();
  const a = await device(server, email, true, time, gate.backend);
  const item = await a.vault.save("login", login("Shape", "v1"));
  await syncNow(a.vault, a.api);
  time.advance(1000);
  await a.vault.save("login", login("Shape", "mine"), item.id);
  const user = server.user(email);
  await reshape(a.vault, user, item.id, time.now() - 500);
  return { server, gate, time, a, item, user };
}

for (const op of ["random", "seal"]) {
  test(`locking while a kind clash is copying the edit (${op}) keeps the queued edit for the next sync`, async () => {
    const { server, gate, time, a, item, user } = await clashed(`clash-${op}@example.com`);
    const queued = { ...a.vault.state.pending[item.id] };
    gate.hold(op);
    const syncing = syncNow(a.vault, a.api);
    const reply = await gate.next(op);
    a.vault.lock();
    reply.release();
    await assert.rejects(syncing, LockedError);
    assert.deepEqual(Object.keys(a.vault.state.pending), [item.id]);
    assert.deepEqual(a.vault.state.pending[item.id], queued);
    assert.deepEqual((a.storage.data.get(STATE_KEY) as LocalState).pending[item.id], queued);
    await a.vault.unlock(PASSWORD);
    const report = await syncNow(a.vault, a.api);
    const copy = report.resolutions.find((resolution) => resolution.kept === "copy");
    assert.ok(copy && copy.id !== item.id);
    assert.deepEqual(a.vault.state.pending, {});
    assert.equal(user.items.get(copy.id)?.kind, "login");
    const b = await device(server, `clash-${op}@example.com`, false, time);
    await syncNow(b.vault, b.api);
    assert.equal((b.vault.items.get(copy.id)?.data as Login).password, "mine");
  });
}

async function shared(email: string) {
  const server = new FakeServer();
  const gate = gatedBackend();
  const time = clock();
  const a = await device(server, email, true, time, gate.backend);
  const b = await device(server, email, false, time);
  const item = await a.vault.save("login", login("Bank", "v1"));
  await syncNow(a.vault, a.api);
  for (const password of ["v2", "v3"]) {
    time.advance(1000);
    await a.vault.save("login", login("Bank", password), item.id);
    await syncNow(a.vault, a.api);
  }
  await syncNow(b.vault, b.api);
  assert.equal(b.vault.state.envelopes[item.id].version, 3);
  time.advance(1000);
  await a.vault.save("login", login("Bank", "v4"), item.id);
  server.user(email).items.delete(item.id);
  return { server, gate, a, b, item };
}

test("an item the server lost comes back under a fresh id while this device keeps its last trusted copy", async () => {
  const { server, a, b, item } = await shared("lost-fresh@example.com");
  const report = await syncNow(a.vault, a.api);
  const copy = report.resolutions.find((resolution) => resolution.kept === "copy");
  assert.ok(copy && copy.id !== item.id);
  assert.deepEqual(a.vault.state.pending, {});
  assert.equal(a.vault.state.envelopes[item.id].version, 3);
  assert.equal((a.vault.items.get(item.id)?.data as Login).password, "v3");
  assert.equal((a.vault.items.get(copy.id)?.data as Login).password, "v4");
  const stored = server.user("lost-fresh@example.com").items;
  assert.equal(stored.get(copy.id)?.version, 1);
  assert.equal(stored.has(item.id), false);
  const before = b.vault.state.cursor;
  const pulled = await syncNow(b.vault, b.api);
  assert.equal(pulled.pulled, 1);
  assert.ok(b.vault.state.cursor > before);
  assert.equal((b.vault.items.get(copy.id)?.data as Login).password, "v4");
  assert.equal(b.vault.state.envelopes[item.id].version, 3);
  await syncNow(b.vault, b.api);
  await syncNow(a.vault, a.api);
});

test("locking while a lost item is being recreated keeps the queued edit for the next sync", async () => {
  const { server, gate, a, b, item } = await shared("lost-lock@example.com");
  const queued = { ...a.vault.state.pending[item.id] };
  gate.hold("seal");
  const syncing = syncNow(a.vault, a.api);
  const reply = await gate.next("seal");
  a.vault.lock();
  reply.release();
  await assert.rejects(syncing, LockedError);
  assert.deepEqual(a.vault.state.pending, { [item.id]: queued });
  assert.equal(a.vault.state.envelopes[item.id].version, 3);
  await a.vault.unlock(PASSWORD);
  const report = await syncNow(a.vault, a.api);
  const copy = report.resolutions.find((resolution) => resolution.kept === "copy");
  assert.ok(copy);
  assert.deepEqual(a.vault.state.pending, {});
  assert.equal(server.user("lost-lock@example.com").items.get(copy.id)?.version, 1);
  await syncNow(b.vault, b.api);
  assert.equal((b.vault.items.get(copy.id)?.data as Login).password, "v4");
});

const FUTURE = "2099-01-01T00:00:00.000Z";

test("a large offline queue drains in batches the server accepts", async () => {
  const server = new FakeServer();
  const a = await device(server, "bulk@example.com", true);
  server.offline = true;
  const ids: string[] = [];
  for (let n = 0; n < 160; n++) {
    const body = n % 2 === 0 ? `${n}:`.padEnd(30_000, "x") : `note ${n}`;
    ids.push((await a.vault.save("note", { title: `Note ${n}`, body })).id);
  }
  await assert.rejects(syncNow(a.vault, a.api), /couldn't be reached/);
  server.offline = false;
  const report = await syncNow(a.vault, a.api);
  assert.equal(report.pushed, 160);
  assert.deepEqual(a.vault.state.pending, {});
  assert.ok(server.batches.length >= 3);
  assert.ok(server.batches.every((size) => size >= 1 && size <= SERVER_MAX_BATCH));
  assert.equal(server.batches.reduce((sum, size) => sum + size, 0), 160);
  const stored = server.user("bulk@example.com").items;
  assert.ok(ids.every((id) => stored.get(id)?.version === 1));
  const b = await device(server, "bulk@example.com", false);
  await syncNow(b.vault, b.api);
  assert.equal(b.vault.list().length, 160);
  assert.equal((b.vault.items.get(ids[4])?.data as Note).body.length, 30_000);
});

test("batches respect both the change count and the body size", () => {
  const big = (n: number) => ({ id: `item-${String(n).padStart(16, "0")}`, kind: "note", expectedVersion: 0, data: "A".repeat(90_000), deleted: false });
  const small = (n: number) => ({ ...big(n), data: "A".repeat(100) });
  const many = batches(Array.from({ length: 250 }, (_, n) => small(n)));
  assert.deepEqual(
    many.map((batch) => batch.length),
    [100, 100, 50],
  );
  const heavy = batches(Array.from({ length: 60 }, (_, n) => big(n)));
  assert.ok(heavy.length > 1);
  for (const batch of heavy) assert.ok(JSON.stringify({ since: 0, changes: batch }).length < Math.min(MAX_BATCH_BYTES + 1024, SERVER_MAX_BODY));
});

test("a forged newer copy with bad ciphertext and an extreme version can't erase or strand a local edit", async () => {
  const server = new FakeServer();
  const time = clock();
  const a = await device(server, "forged@example.com", true, time);
  const item = await a.vault.save("login", login("Bank", "v1"));
  await syncNow(a.vault, a.api);
  const good = { ...server.user("forged@example.com").items.get(item.id)! };
  time.advance(1000);
  await a.vault.save("login", login("Bank", "local-edit"), item.id);
  const user = server.user("forged@example.com");
  user.cursor += 1;
  user.items.set(item.id, { ...good, version: 2_147_483_647, revision: user.cursor, data: tamper(good.data!), updatedAt: FUTURE });
  await assert.rejects(syncNow(a.vault, a.api), /kept changing/);
  assert.equal((a.vault.items.get(item.id)?.data as Login).password, "local-edit");
  assert.equal(a.vault.state.pending[item.id].baseVersion, 1);
  assert.equal(a.vault.damaged.size, 0);
  user.items.set(item.id, good);
  await syncNow(a.vault, a.api);
  assert.equal(user.items.get(item.id)?.version, 2);
  assert.deepEqual(a.vault.state.pending, {});
  const b = await device(server, "forged@example.com", false, time);
  await syncNow(b.vault, b.api);
  assert.equal((b.vault.items.get(item.id)?.data as Login).password, "local-edit");
});

test("a forged reply keeps an unsynced edit queued at its original version and the trusted copy untouched", async () => {
  const server = new FakeServer();
  const time = clock();
  const a = await device(server, "queued@example.com", true, time);
  const item = await a.vault.save("login", login("Mail", "v1"));
  await syncNow(a.vault, a.api);
  const trusted = { ...a.vault.state.envelopes[item.id] };
  time.advance(1000);
  await a.vault.save("login", login("Mail", "unsynced"), item.id);
  const user = server.user("queued@example.com");
  user.cursor += 1;
  user.items.set(item.id, { ...trusted, version: 9, revision: user.cursor, data: tamper(trusted.data!), updatedAt: FUTURE });
  const page = await a.api.pull(a.vault.state.cursor, 200);
  const resolutions: Resolution[] = [];
  await a.vault.transact((txn) => apply(a.vault, txn, page.items, resolutions));
  assert.deepEqual(resolutions, []);
  assert.deepEqual(a.vault.state.envelopes[item.id], trusted);
  assert.equal(a.vault.state.pending[item.id].baseVersion, 1);
  assert.equal((a.vault.items.get(item.id)?.data as Login).password, "unsynced");
});

test("a remote tombstone dated in the future never deletes a newer local edit", async () => {
  const server = new FakeServer();
  const time = clock();
  const a = await device(server, "tomb@example.com", true, time);
  const b = await device(server, "tomb@example.com", false, time);
  const item = await a.vault.save("login", login("Keep", "v1"));
  await syncNow(a.vault, a.api);
  await syncNow(b.vault, b.api);
  time.advance(1000);
  await a.vault.save("login", login("Keep", "still-here"), item.id);
  await b.vault.remove(item.id);
  await syncNow(b.vault, b.api);
  const user = server.user("tomb@example.com");
  user.items.set(item.id, { ...user.items.get(item.id)!, updatedAt: FUTURE });
  await syncNow(a.vault, a.api);
  assert.equal((a.vault.items.get(item.id)?.data as Login).password, "still-here");
  assert.equal(user.items.get(item.id)?.deleted, false);
  assert.equal(user.items.get(item.id)?.version, 3);
});

test("an item the server lost is created again instead of wedging every later sync", async () => {
  const server = new FakeServer();
  const time = clock();
  const a = await device(server, "lost@example.com", true, time);
  const item = await a.vault.save("login", login("Lost", "v1"));
  await syncNow(a.vault, a.api);
  time.advance(1000);
  await a.vault.save("login", login("Lost", "v2"), item.id);
  const gone = await a.vault.save("note", { title: "Gone", body: "x" });
  await syncNow(a.vault, a.api);
  await a.vault.remove(gone.id);
  time.advance(1000);
  await a.vault.save("login", login("Lost", "v3"), item.id);
  server.user("lost@example.com").items.delete(item.id);
  server.user("lost@example.com").items.delete(gone.id);
  const report = await syncNow(a.vault, a.api);
  assert.deepEqual(a.vault.state.pending, {});
  const copy = report.resolutions.find((resolution) => resolution.kept === "copy");
  assert.ok(copy && copy.id !== item.id);
  assert.equal(server.user("lost@example.com").items.get(copy.id)?.version, 1);
  assert.equal(server.user("lost@example.com").items.has(item.id), false);
  assert.equal(server.user("lost@example.com").items.has(gone.id), false);
  assert.equal((a.vault.items.get(copy.id)?.data as Login).password, "v3");
  await syncNow(a.vault, a.api);
  const b = await device(server, "lost@example.com", false, time);
  await syncNow(b.vault, b.api);
  assert.equal((b.vault.items.get(copy.id)?.data as Login).password, "v3");
});

test("an item whose kind changed on the server is kept as a copy instead of failing every sync", async () => {
  const server = new FakeServer();
  const time = clock();
  const a = await device(server, "kind@example.com", true, time);
  const item = await a.vault.save("login", login("Shape", "v1"));
  await syncNow(a.vault, a.api);
  time.advance(1000);
  await a.vault.save("login", login("Shape", "mine"), item.id);
  const user = server.user("kind@example.com");
  await reshape(a.vault, user, item.id, time.now() - 500);
  const report = await syncNow(a.vault, a.api);
  const copy = report.resolutions.find((resolution) => resolution.kept === "copy");
  assert.ok(copy && copy.id !== item.id);
  assert.deepEqual(a.vault.state.pending, {});
  assert.equal((a.vault.items.get(copy.id)?.data as Login).password, "mine");
  assert.equal(user.items.get(copy.id)?.kind, "login");
  await syncNow(a.vault, a.api);
});
