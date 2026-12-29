import assert from "node:assert/strict";
import { test } from "node:test";

import { webcrypto } from "node:crypto";
import { createEngine } from "../ext/engine.js";
import { rpcBackend } from "../src/backend.ts";
import type { CryptoBackend } from "../src/backend.ts";
import type { Login } from "../src/items.ts";
import { syncNow } from "../src/sync.ts";
import { HOST_STORAGE_BYTES, LAST_USED_EVERY_MS, LockedError, STATE_KEY, StorageError, VAULT_STORAGE_BUDGET, Vault } from "../src/vault.ts";
import type { LocalState } from "../src/vault.ts";
import { PASSWORD, device, gatedBackend, login } from "./devices.ts";
import { FakeServer } from "./fakeServer.ts";
import { backend, clock } from "./helpers.ts";

function failingWrites(storage: { set(key: string, value: unknown): Promise<void> }) {
  const honest = storage.set.bind(storage);
  const control = { failing: false, writes: 0 };
  storage.set = async (key: string, value: unknown) => {
    control.writes++;
    if (control.failing) throw new Error("plugin storage is limited to 4 MB");
    await honest(key, value);
  };
  return control;
}

test("a save that can't be written to disk changes nothing in memory and says why", async () => {
  const server = new FakeServer();
  const a = await device(server, "disk@example.com", true);
  const kept = await a.vault.save("login", login("Kept", "v1"));
  const control = failingWrites(a.storage);
  const before = JSON.stringify(a.vault.state);
  control.failing = true;
  await assert.rejects(a.vault.save("login", login("Lost", "v2")), (error: Error) => error instanceof StorageError && /nothing changed/.test(error.message));
  await assert.rejects(a.vault.save("login", login("Kept", "edited"), kept.id), StorageError);
  await assert.rejects(a.vault.remove(kept.id), StorageError);
  assert.equal(JSON.stringify(a.vault.state), before);
  assert.deepEqual(a.vault.list().map((item) => (item.data as Login).password), ["v1"]);
  control.failing = false;
  const reloaded = await Vault.load(backend, a.storage, a.vault.state.server, a.vault.state.userId);
  assert.equal(JSON.stringify(reloaded.state), before);
});

test("a pulled page that can't be written leaves the cursor and copies where they were", async () => {
  const server = new FakeServer();
  const a = await device(server, "pulldisk@example.com", true);
  for (let n = 0; n < 3; n++) await a.vault.save("login", login(`Site ${n}`, `pw-${n}`));
  await syncNow(a.vault, a.api);
  const b = await device(server, "pulldisk@example.com", false);
  const control = failingWrites(b.storage);
  control.failing = true;
  await assert.rejects(syncNow(b.vault, b.api), StorageError);
  assert.equal(b.vault.state.cursor, 0);
  assert.deepEqual(b.vault.state.envelopes, {});
  assert.equal(b.vault.list().length, 0);
  control.failing = false;
  await syncNow(b.vault, b.api);
  assert.equal(b.vault.list().length, 3);
  assert.equal((b.storage.data.get(STATE_KEY) as LocalState).cursor, b.vault.state.cursor);
});

test("the vault refuses to outgrow Ardia's 4 MiB plugin storage before it writes", async () => {
  const server = new FakeServer();
  const a = await device(server, "budget@example.com", true);
  const kept = await a.vault.save("login", login("Kept", "v1"));
  const control = failingWrites(a.storage);
  const room = VAULT_STORAGE_BUDGET - JSON.stringify(a.vault.state).length - 400;
  const filler = { ...a.vault.state.envelopes[kept.id], id: "filler-0000000000000000", data: "A".repeat(room), revision: 1 };
  a.vault.state = { ...a.vault.state, envelopes: { ...a.vault.state.envelopes, [filler.id]: filler } };
  const before = JSON.stringify(a.vault.state);
  await assert.rejects(a.vault.save("login", login("Big", "x".repeat(2000))), (error: Error) => error instanceof StorageError && error.message.includes(`${HOST_STORAGE_BYTES / 1024 / 1024} MiB`));
  assert.equal(control.writes, 0);
  assert.equal(JSON.stringify(a.vault.state), before);
  assert.ok(VAULT_STORAGE_BUDGET < HOST_STORAGE_BYTES);
});

const sizeOf = (vault: Vault) => JSON.stringify(vault.state).length;

function fillTo(vault: Vault, target: number): void {
  const template = Object.values(vault.state.envelopes)[0]!;
  const filler = { ...template, id: "filler-0000000000000000", data: "", revision: 1 };
  vault.state = { ...vault.state, envelopes: { ...vault.state.envelopes, [filler.id]: filler } };
  const missing = target - sizeOf(vault);
  vault.state = { ...vault.state, envelopes: { ...vault.state.envelopes, [filler.id]: { ...filler, data: "A".repeat(missing) } } };
  assert.equal(sizeOf(vault), target);
}

test("a vault filled to the storage limit can still delete, and the delete frees space and syncs", async () => {
  const server = new FakeServer();
  const email = "full@example.com";
  const a = await device(server, email, true, clock());
  const big = await a.vault.save("note", { title: "Big", body: "x".repeat(30_000) });
  await syncNow(a.vault, a.api);
  fillTo(a.vault, VAULT_STORAGE_BUDGET - 64);
  await assert.rejects(a.vault.save("login", login("More", "pw")), StorageError);
  const before = sizeOf(a.vault);
  await a.vault.remove(big.id);
  assert.ok(sizeOf(a.vault) < before, `${sizeOf(a.vault)} >= ${before}`);
  assert.equal(a.vault.state.pending[big.id]?.deleted, true);
  assert.equal(a.vault.items.has(big.id), false);
  assert.equal((a.storage.data.get(STATE_KEY) as LocalState).pending[big.id]?.deleted, true);
  await syncNow(a.vault, a.api);
  assert.deepEqual(a.vault.state.pending, {});
  assert.equal(server.user(email).items.get(big.id)?.deleted, true);
});

const zeroed = (bytes: Uint8Array) => bytes.every((byte) => byte === 0);

test("locking while unlock is still unwrapping the key keeps the vault locked and wipes the late key", async () => {
  const server = new FakeServer();
  const gate = gatedBackend();
  const a = await device(server, "unwrap@example.com", true, clock(), gate.backend);
  await a.vault.save("login", login("Bank", "bank-secret"));
  a.vault.lock();
  gate.hold("open");
  const unlocking = a.vault.unlock(PASSWORD);
  const reply = await gate.next("open");
  a.vault.lock();
  reply.release();
  await assert.rejects(unlocking, LockedError);
  assert.equal(a.vault.unlocked, false);
  assert.equal(a.vault.vaultKey, null);
  assert.equal(a.vault.items.size, 0);
  assert.equal(reply.result.length, 32);
  assert.ok(zeroed(reply.result));
});

test("locking while unlock is decrypting items leaves no plaintext behind", async () => {
  const server = new FakeServer();
  const gate = gatedBackend();
  const a = await device(server, "decrypt@example.com", true, clock(), gate.backend);
  await a.vault.save("login", login("Bank", "bank-secret"));
  await syncNow(a.vault, a.api);
  a.vault.lock();
  gate.hold("open", 2);
  const unlocking = a.vault.unlock(PASSWORD);
  (await gate.next("open")).release();
  const item = await gate.next("open");
  a.vault.lock();
  item.release();
  await assert.rejects(unlocking, LockedError);
  assert.equal(a.vault.unlocked, false);
  assert.equal(a.vault.vaultKey, null);
  assert.equal(a.vault.items.size, 0);
  assert.equal(a.vault.damaged.size, 0);
});

test("locking during a sync drops the late decrypt and never stores the unverified envelope", async () => {
  const server = new FakeServer();
  const gate = gatedBackend();
  const a = await device(server, "sync@example.com", true, clock(), gate.backend);
  const b = await device(server, "sync@example.com", false, clock(), gate.backend);
  const saved = await a.vault.save("login", login("Mail", "mail-secret"));
  await syncNow(a.vault, a.api);
  gate.hold("open");
  const syncing = syncNow(b.vault, b.api);
  const reply = await gate.next("open");
  const key = b.vault.vaultKey!;
  b.vault.lock();
  reply.release();
  await assert.rejects(syncing, LockedError);
  assert.ok(zeroed(key));
  assert.equal(b.vault.vaultKey, null);
  assert.equal(b.vault.items.size, 0);
  assert.equal(b.vault.state.envelopes[saved.id], undefined);
  await b.vault.unlock(PASSWORD);
  await syncNow(b.vault, b.api);
  assert.equal(b.vault.items.get(saved.id)?.data.title, "Mail");
});

test("locking while a save is sealing refuses the save instead of showing it in a locked vault", async () => {
  const server = new FakeServer();
  const gate = gatedBackend();
  const a = await device(server, "seal@example.com", true, clock(), gate.backend);
  gate.hold("seal");
  const saving = a.vault.save("login", login("Late", "late-secret"));
  const reply = await gate.next("seal");
  a.vault.lock();
  reply.release();
  await assert.rejects(saving, LockedError);
  assert.equal(a.vault.items.size, 0);
  assert.deepEqual(a.vault.state.pending, {});
});

test("recording a fill again within a day neither decrypts nor writes the vault to disk", async () => {
  const time = clock();
  const seen = { opens: 0, writes: 0 };
  const counting: CryptoBackend = { ...backend, open: (...args) => (seen.opens++, backend.open(...args)) };
  const a = await device(new FakeServer(), "touch@example.com", true, time, counting);
  const saved = await a.vault.save("login", login("Bank", "pw"));
  assert.equal(await a.vault.touchLastUsed(saved.id, time.now()), true);
  const honest = a.storage.set.bind(a.storage);
  a.storage.set = async (key, value) => {
    seen.writes++;
    await honest(key, value);
  };
  seen.opens = 0;
  time.advance(60_000);
  assert.equal(await a.vault.touchLastUsed(saved.id, time.now()), false);
  await a.vault.transact(async () => {});
  assert.deepEqual(seen, { opens: 0, writes: 0 });
  time.advance(LAST_USED_EVERY_MS);
  assert.equal(await a.vault.touchLastUsed(saved.id, time.now()), true);
  assert.equal(seen.writes, 1);
  assert.equal((a.vault.items.get(saved.id)?.data as Login).lastUsedAt, time.now());
});

test("unlock batches item decryption over the crypto bridge and isolates damaged items", async () => {
  const server = new FakeServer();
  const a = await device(server, "batch@example.com", true);
  const count = 300;
  for (let i = 0; i < count; i++) await a.vault.save("login", login(`Site ${i}`, `pw-${i}`));
  await syncNow(a.vault, a.api);
  const badId = Object.keys(a.vault.state.envelopes)[10];
  a.vault.state.envelopes[badId] = { ...a.vault.state.envelopes[badId], data: "AAAA" };

  const run = createEngine(webcrypto);
  const calls: Record<string, number> = {};
  const counting = rpcBackend(async (op, args) => {
    calls[op] = (calls[op] ?? 0) + 1;
    return run(op, args);
  });
  const reopened = new Vault(counting, a.storage, structuredClone(a.vault.state));
  await reopened.unlock(PASSWORD);

  assert.equal(reopened.items.size, count - 1);
  assert.equal(reopened.damaged.has(badId), true);
  assert.equal(calls.open ?? 0, 1);
  assert.equal(calls.openMany, Math.ceil(count / 128));
});
