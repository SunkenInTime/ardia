import assert from "node:assert/strict";
import { test } from "node:test";

import { ConflictError, VaultApi } from "../src/api.ts";
import { AuthClient, SESSION_SECRET } from "../src/auth.ts";
import { fromBase64, toBase64Url } from "../src/bytes.ts";
import type { Login } from "../src/items.ts";
import { SyncProtocolError } from "../src/pages.ts";
import { MAX_PULL_PAGES, pull, push, syncNow } from "../src/sync.ts";
import { RollbackError, STATE_KEY } from "../src/vault.ts";
import { PASSWORD, SERVER, device, holdReply, login, synced, tamper } from "./devices.ts";
import { FakeServer, SERVER_MAX_RESPONSE } from "./fakeServer.ts";
import { backend, clock, fromFetch } from "./helpers.ts";

test("two devices converge through delta pulls, and the server only ever holds ciphertext", async () => {
  const server = new FakeServer();
  const a = await device(server, "a@example.com", true);
  const saved = await a.vault.save("login", login("GitHub", "s3cret-pass"));
  await a.vault.save("note", { title: "Wi-Fi", body: "router-pass-123" });
  const report = await syncNow(a.vault, a.api);
  assert.equal(report.pushed, 2);
  assert.deepEqual(a.vault.state.pending, {});
  const b = await device(server, "a@example.com", false);
  await syncNow(b.vault, b.api);
  assert.equal((b.vault.items.get(saved.id)?.data as Login).password, "s3cret-pass");
  assert.equal(b.vault.list().length, 2);
  const wire = JSON.stringify(server.seen) + JSON.stringify([...server.user("a@example.com").items.values()]);
  for (const secret of ["s3cret-pass", "router-pass-123", "GitHub", "Wi-Fi", PASSWORD]) assert.ok(!wire.includes(secret), secret);
});

test("a vault larger than one response pulls across byte-capped pages without skipping or repeating an item", async () => {
  const server = new FakeServer();
  const a = await device(server, "big@example.com", true);
  const body = "x".repeat(32 * 1024);
  const saved = new Set<string>();
  for (let n = 0; n < 80; n++) saved.add((await a.vault.save("note", { title: `Note ${n}`, body })).id);
  assert.equal((await syncNow(a.vault, a.api)).pushed, 80);
  assert.equal(new Set(server.pulledIds).size, server.pulledIds.length);
  server.pulledIds.length = 0;
  server.pageBytes.length = 0;
  const b = await device(server, "big@example.com", false);
  const report = await syncNow(b.vault, b.api);
  assert.equal(report.pulled, 80);
  assert.ok(server.pageBytes.length >= 2, `expected several pages, got ${server.pageBytes.length}`);
  for (const bytes of server.pageBytes) assert.ok(bytes < SERVER_MAX_RESPONSE, `a page of ${bytes} bytes broke the budget`);
  assert.equal(server.pulledIds.length, 80);
  assert.deepEqual(new Set(server.pulledIds), saved);
  assert.deepEqual(new Set(b.vault.list().map((item) => item.id)), saved);
  assert.equal(b.vault.state.cursor, Math.max(...[...server.user("big@example.com").items.values()].map((item) => item.revision)));
});

test("edits made offline wait in the queue and push when the server is back", async () => {
  const server = new FakeServer();
  const a = await device(server, "q@example.com", true);
  server.offline = true;
  const item = await a.vault.save("login", login("Offline", "first"));
  await assert.rejects(syncNow(a.vault, a.api), /couldn't be reached/);
  assert.equal(Object.keys(a.vault.state.pending).length, 1);
  const stored = (await a.storage.get(STATE_KEY)) as { pending: Record<string, { data: string }> };
  assert.ok(!JSON.stringify(stored).includes("first"));
  server.offline = false;
  await syncNow(a.vault, a.api);
  assert.deepEqual(a.vault.state.pending, {});
  assert.equal(server.user("q@example.com").items.get(item.id)?.version, 1);
});

test("a conflicting edit keeps the newer change on both devices", async () => {
  const server = new FakeServer();
  const time = clock();
  const a = await device(server, "c@example.com", true, time);
  const item = await a.vault.save("login", login("Shared", "v1"));
  await syncNow(a.vault, a.api);
  const b = await device(server, "c@example.com", false, time);
  await syncNow(b.vault, b.api);
  time.advance(1000);
  await a.vault.save("login", { ...login("Shared", "from-a"), urls: ["https://github.com"] }, item.id);
  time.advance(1000);
  await b.vault.save("login", login("Shared", "from-b"), item.id);
  await syncNow(a.vault, a.api);
  const bReport = await syncNow(b.vault, b.api);
  assert.deepEqual(bReport.resolutions, [{ id: item.id, kept: "local" }]);
  const aReport = await syncNow(a.vault, a.api);
  assert.equal(aReport.pulled, 1);
  assert.equal((a.vault.items.get(item.id)?.data as Login).password, "from-b");
  assert.equal((b.vault.items.get(item.id)?.data as Login).password, "from-b");
  assert.equal(server.user("c@example.com").items.get(item.id)?.version, 3);
});

test("an older local edit loses to a newer remote one and is dropped", async () => {
  const server = new FakeServer();
  const time = clock();
  const a = await device(server, "o@example.com", true, time);
  const item = await a.vault.save("login", login("Shared", "v1"));
  await syncNow(a.vault, a.api);
  const b = await device(server, "o@example.com", false, time);
  await syncNow(b.vault, b.api);
  time.advance(1000);
  await b.vault.save("login", login("Shared", "older"), item.id);
  time.advance(1000);
  await a.vault.save("login", login("Shared", "newer"), item.id);
  await syncNow(a.vault, a.api);
  const report = await syncNow(b.vault, b.api);
  assert.deepEqual(report.resolutions, [{ id: item.id, kept: "remote" }]);
  assert.equal((b.vault.items.get(item.id)?.data as Login).password, "newer");
  assert.deepEqual(b.vault.state.pending, {});
});

test("deletes travel as sealed tombstones and a never-synced item disappears without reaching the server", async () => {
  const server = new FakeServer();
  const a = await device(server, "t@example.com", true);
  const item = await a.vault.save("login", login("Doomed", "x"));
  await syncNow(a.vault, a.api);
  const b = await device(server, "t@example.com", false);
  await syncNow(b.vault, b.api);
  await a.vault.remove(item.id);
  await syncNow(a.vault, a.api);
  await syncNow(b.vault, b.api);
  assert.equal(b.vault.items.has(item.id), false);
  assert.equal(b.vault.state.envelopes[item.id].deleted, true);
  const tombstone = server.user("t@example.com").items.get(item.id)!;
  assert.equal(typeof tombstone.data, "string");
  assert.ok(tombstone.data.length >= 40);
  const draft = await a.vault.save("note", { title: "Draft", body: "" });
  await a.vault.remove(draft.id);
  assert.equal(a.vault.items.has(draft.id), false);
  assert.equal(a.vault.state.pending[draft.id].deleted, true);
  await syncNow(a.vault, a.api);
  assert.deepEqual(a.vault.state.pending, {});
  assert.equal(server.user("t@example.com").items.has(draft.id), false);
  assert.equal(a.vault.items.has(draft.id), false);
});

test("a server replaying an older copy of an item is caught as a rollback", async () => {
  const server = new FakeServer();
  const a = await device(server, "r@example.com", true);
  const item = await a.vault.save("login", login("Bank", "v1"));
  await syncNow(a.vault, a.api);
  const old = { ...server.user("r@example.com").items.get(item.id)! };
  await a.vault.save("login", login("Bank", "v2"), item.id);
  await syncNow(a.vault, a.api);
  const user = server.user("r@example.com");
  user.cursor += 1;
  user.items.set(item.id, { ...old, revision: user.cursor });
  await assert.rejects(syncNow(a.vault, a.api), RollbackError);
  assert.equal((a.vault.items.get(item.id)?.data as Login).password, "v2");
});

test("a tampered envelope is set aside as damaged without breaking the rest of the vault", async () => {
  const server = new FakeServer();
  const a = await device(server, "d@example.com", true);
  const good = await a.vault.save("login", login("Good", "fine"));
  const bad = await a.vault.save("login", login("Bad", "evil"));
  await syncNow(a.vault, a.api);
  const b = await device(server, "d@example.com", false);
  const user = server.user("d@example.com");
  const raw = fromBase64(user.items.get(bad.id)!.data!);
  raw[raw.length - 1] ^= 1;
  user.items.set(bad.id, { ...user.items.get(bad.id)!, data: toBase64Url(raw) });
  await syncNow(b.vault, b.api);
  assert.ok(b.vault.items.has(good.id));
  assert.ok(!b.vault.items.has(bad.id));
  assert.deepEqual([...b.vault.damaged], [bad.id]);
});

test("locking wipes the vault key and plaintext, and unlock needs the master password", async () => {
  const server = new FakeServer();
  const a = await device(server, "l@example.com", true);
  const item = await a.vault.save("login", login("Locked", "hidden"));
  const key = a.vault.vaultKey!;
  a.vault.lock();
  assert.equal(a.vault.unlocked, false);
  assert.ok(key.every((byte) => byte === 0));
  assert.equal(a.vault.items.size, 0);
  await assert.rejects(a.vault.save("login", login("x", "y")), /locked/);
  await assert.rejects(a.vault.unlock("wrong password here"), /master password is wrong/);
  await a.vault.unlock(PASSWORD);
  assert.equal((a.vault.items.get(item.id)?.data as Login).password, "hidden");
});

test("the session token lives in secrets, sign-in errors are friendly, and sign-out forgets it", async () => {
  const server = new FakeServer();
  const a = await device(server, "s@example.com", true);
  const stored = JSON.parse((await a.secrets.get(SESSION_SECRET))!);
  assert.equal(stored.server, SERVER);
  assert.ok(stored.token.startsWith("token-"));
  assert.ok(!JSON.stringify([...a.storage.data.values()]).includes(stored.token));
  const fresh = new AuthClient(new VaultApi(SERVER, fromFetch(server.fetch)), backend, a.secrets);
  assert.equal((await fresh.restore())?.userId, stored.userId);
  assert.equal((await fresh.refresh())?.email, "s@example.com");
  const elsewhere = new AuthClient(new VaultApi("https://other.test", fromFetch(server.fetch)), backend, a.secrets);
  assert.equal(await elsewhere.restore(), null);
  await assert.rejects(fresh.signIn("s@example.com", "not the password"), /email or master password is wrong/);
  await assert.rejects(fresh.signUp("bad-email", PASSWORD), /valid email/);
  await assert.rejects(fresh.signUp("n@example.com", "short"), /at least 12/);
  await a.auth.signOut();
  assert.equal(await a.secrets.get(SESSION_SECRET), null);
  assert.equal(server.sessions.size, 0);
  const sent = server.seen.find((entry) => entry.path === "/api/auth/sign-in/email");
  assert.ok(sent && !sent.body.includes(PASSWORD));
  assert.throws(() => new VaultApi("http://vault.example.com", fromFetch(server.fetch)), /https/);
  assert.equal(new VaultApi("http://localhost:3000/", fromFetch(server.fetch)).server, "http://localhost:3000");
});

test("a paused sign-in says how long to wait", async () => {
  for (const [retryAfter, wait] of [["900", "15 minutes"], ["61", "2 minutes"], ["30", "a minute"], [undefined, "a minute"]] as const) {
    const headers: Record<string, string> = retryAfter ? { "retry-after": retryAfter } : {};
    const api = new VaultApi(SERVER, async () => ({ status: 429, headers, body: "" }));
    await assert.rejects(api.signIn("s@example.com", "secret"), { message: `too many requests; try again in ${wait}` });
  }
});

async function seeded(email: string) {
  const server = new FakeServer();
  const a = await device(server, email, true);
  for (let n = 0; n < 4; n++) await a.vault.save("login", login(`Site ${n}`, `pw-${n}`));
  await syncNow(a.vault, a.api);
  const b = await device(server, email, false);
  const items = [...server.user(email).items.values()].sort((x, y) => x.revision - y.revision);
  return { b, items };
}

test("the cursor only advances to the highest revision applied, whatever the server's cursor claims", async () => {
  const { b, items } = await seeded("jump@example.com");
  const honest = b.api.pull.bind(b.api);
  b.api.pull = async () => ({ items: [items[0]], nextRevision: items[3].revision + 1000, hasMore: false });
  await pull(b.vault, b.api);
  assert.equal(b.vault.state.cursor, items[0].revision);
  b.api.pull = honest;
  await syncNow(b.vault, b.api);
  assert.equal(b.vault.list().length, 4);
  assert.equal(b.vault.state.cursor, items[3].revision);
});

test("hasMore without progress stops the pull, and an unreadable page changes nothing", async () => {
  const { b } = await seeded("stuck@example.com");
  let calls = 0;
  b.api.pull = async (since) => {
    calls++;
    return { items: [], nextRevision: since, hasMore: true };
  };
  assert.equal(await pull(b.vault, b.api), 0);
  assert.equal(calls, 1);
  b.api.pull = async () => JSON.parse('{"items":"nope","hasMore":false}');
  await assert.rejects(pull(b.vault, b.api), SyncProtocolError);
  assert.equal(b.vault.state.cursor, 0);
});

test("an unauthenticated 409 with another kind never discards a queued delete", async () => {
  const { a, item, user } = await synced("forged-409@example.com");
  await a.vault.remove(item.id);
  const queued = { ...a.vault.state.pending[item.id] };
  const known = user.items.get(item.id)!;
  const forged = { ...known, kind: "note", version: known.version + 1, revision: known.revision + 1, data: tamper(known.data) };
  const honest = a.api.sync.bind(a.api);
  a.api.sync = async () => {
    throw new ConflictError({ conflicts: [forged] });
  };
  await assert.rejects(syncNow(a.vault, a.api), /kept changing/);
  assert.deepEqual(a.vault.state.pending[item.id], queued);
  assert.ok(a.vault.rejected.has(item.id));
  a.api.sync = honest;
  await syncNow(a.vault, a.api);
  assert.deepEqual(a.vault.state.pending, {});
  assert.equal(user.items.get(item.id)?.deleted, true);
});

function forge(user: ReturnType<FakeServer["user"]>, id: string, fields: { deleted: boolean; data: string; version?: number }) {
  const current = user.items.get(id)!;
  user.cursor += 1;
  user.items.set(id, { ...current, ...fields, version: fields.version ?? current.version + 1, revision: user.cursor });
}

test("a server can't forge a deletion: unauthenticated tombstones never erase a trusted item", async () => {
  const { a, item, user } = await synced("forge-tomb@example.com");
  const random = toBase64Url(Uint8Array.of(1, ...(await backend.random(300))));
  forge(user, item.id, { deleted: true, data: random });
  const report = await syncNow(a.vault, a.api);
  assert.equal(report.rejected, 1);
  assert.equal((a.vault.items.get(item.id)?.data as Login).password, "trusted");
  assert.equal(a.vault.state.envelopes[item.id].deleted, false);
  assert.equal(a.vault.state.envelopes[item.id].version, 1);
});

test("flipping the deleted flag on real ciphertext is caught in both directions", async () => {
  const { a, item, user } = await synced("flip@example.com");
  const real = user.items.get(item.id)!;
  await assert.rejects(a.vault.open(real.id, real.kind, real.version, real.data, true), /whether an item is deleted/);
  await a.vault.remove(item.id);
  const tombstone = a.vault.state.pending[item.id];
  assert.equal(tombstone.deleted, true);
  assert.equal(await a.vault.open(item.id, "login", tombstone.version, tombstone.data, true), null);
  await assert.rejects(a.vault.open(item.id, "login", tombstone.version, tombstone.data, false), /whether an item is deleted/);
});

test("a genuine tombstone from another device is verified and removes the item", async () => {
  const { server, time, a, item } = await synced("genuine@example.com");
  const b = await device(server, "genuine@example.com", false, time);
  await syncNow(b.vault, b.api);
  await b.vault.remove(item.id);
  await syncNow(b.vault, b.api);
  const report = await syncNow(a.vault, a.api);
  assert.equal(report.rejected, 0);
  assert.equal(a.vault.items.has(item.id), false);
  assert.equal(a.vault.state.envelopes[item.id].deleted, true);
  const stored = server.user("genuine@example.com").items.get(item.id)!;
  assert.ok(fromBase64(stored.data).length > 29);
});

test("409 entries for ids outside the submitted batch are ignored", async () => {
  const { server, time, a, user } = await synced("scoped@example.com");
  const other = await a.vault.save("login", login("Other", "v1"));
  await syncNow(a.vault, a.api);
  for (let n = 0; n < 100; n++) await a.vault.save("note", { title: `Note ${n}`, body: "x" });
  time.advance(1000);
  await a.vault.save("login", login("Other", "queued-edit"), other.id);
  const original = server.apply.bind(server);
  let forged = false;
  server.apply = (owner, changes) => {
    if (forged || changes.some((change) => change.id === other.id)) return original(owner, changes);
    forged = true;
    const victim = { ...user.items.get(other.id)!, version: 40, deleted: true, data: toBase64Url(Uint8Array.of(1, ...new Uint8Array(64))) };
    return { ok: false as const, conflicts: [victim], missing: [other.id] };
  };
  const report = await syncNow(a.vault, a.api);
  assert.ok(forged);
  assert.deepEqual(report.resolutions, []);
  assert.equal(report.rejected, 0);
  assert.deepEqual(a.vault.state.pending, {});
  assert.equal(a.vault.state.envelopes[other.id].version, 2);
  assert.equal((a.vault.items.get(other.id)?.data as Login).password, "queued-edit");
  assert.equal([...a.vault.items.values()].filter((entry) => entry.kind === "login" && (entry.data as Login).title === "Other").length, 1);
});

test("a delete the server reports missing stays deleted, keeps its version and is never counted as damaged", async () => {
  const { a, item, user } = await synced("missing@example.com");
  await a.vault.remove(item.id);
  user.items.delete(item.id);
  await syncNow(a.vault, a.api);
  assert.deepEqual(a.vault.state.pending, {});
  assert.equal(a.vault.state.envelopes[item.id].version, 1);
  assert.equal(a.vault.state.envelopes[item.id].deleted, true);
  assert.equal(a.vault.items.has(item.id), false);
  a.vault.lock();
  await a.vault.unlock(PASSWORD);
  assert.equal(a.vault.items.has(item.id), false);
  assert.equal(a.vault.damaged.size, 0);
});

test("deleting a login while its first upload is in flight deletes it on the server instead of resurrecting it", async () => {
  const server = new FakeServer();
  const time = clock();
  const a = await device(server, "inflight@example.com", true, time);
  const item = await a.vault.save("login", login("Fresh", "brand-new"));
  const gate = holdReply(server, "/api/v1/vault/sync");
  const syncing = syncNow(a.vault, a.api);
  await gate.arrived;
  await a.vault.remove(item.id);
  gate.release();
  await syncing;
  await syncNow(a.vault, a.api);
  assert.deepEqual(a.vault.state.pending, {});
  assert.equal(a.vault.items.has(item.id), false);
  const stored = server.user("inflight@example.com").items.get(item.id)!;
  assert.equal(stored.deleted, true);
  assert.equal(stored.version, 2);
  const b = await device(server, "inflight@example.com", false, time);
  await syncNow(b.vault, b.api);
  assert.equal(b.vault.items.has(item.id), false);
});

test("rejected replies never advance the cursor, and pull still stops at MAX_PULL_PAGES", async () => {
  const { a, item, user } = await synced("endless@example.com");
  const base = user.items.get(item.id)!;
  const start = a.vault.state.cursor;
  let damagedCalls = 0;
  const honest = a.api.pull.bind(a.api);
  a.api.pull = async () => {
    damagedCalls++;
    return {
      items: [{ ...base, id: "forged-000000000001", version: 1, revision: Number.MAX_SAFE_INTEGER, data: tamper(base.data) }],
      nextRevision: Number.MAX_SAFE_INTEGER,
      hasMore: true,
    };
  };
  await pull(a.vault, a.api);
  assert.equal(damagedCalls, 1);
  assert.equal(a.vault.state.cursor, start);
  a.api.pull = honest;
  const fresh = await a.vault.save("note", { title: "After", body: "ok" });
  await syncNow(a.vault, a.api);
  assert.equal(a.vault.items.has(fresh.id), true);

  let validCalls = 0;
  a.api.pull = async (since) => {
    validCalls++;
    return {
      items: [{ ...base, revision: since + 1 }],
      nextRevision: since + 1,
      hasMore: true,
    };
  };
  await pull(a.vault, a.api);
  assert.equal(validCalls, MAX_PULL_PAGES);
});

test("a damaged item on an early page never traps later healthy pages, and push acknowledgements never skip remote pages", async () => {
  const { server, a } = await synced("paging@example.com");
  const damaged = await a.vault.save("note", { title: "Damaged", body: "bad" });
  const healthy1 = await a.vault.save("note", { title: "Healthy 1", body: "ok1" });
  const healthy2 = await a.vault.save("note", { title: "Healthy 2", body: "ok2" });
  await syncNow(a.vault, a.api);
  const user = server.user("paging@example.com");
  const bad = user.items.get(damaged.id)!;
  const h1 = user.items.get(healthy1.id)!;
  const h2 = user.items.get(healthy2.id)!;
  user.items.set(damaged.id, { ...bad, data: tamper(bad.data) });

  const b = await device(server, "paging@example.com", false);
  const honestPull = b.api.pull.bind(b.api);
  let pulls = 0;
  b.api.pull = async (since) => {
    pulls++;
    if (since < h1.revision) return { items: [user.items.get(damaged.id)!, h1], nextRevision: h1.revision, hasMore: true };
    return { items: [h2], nextRevision: h2.revision, hasMore: false };
  };
  await pull(b.vault, b.api);
  assert.equal(pulls, 2);
  assert.equal(b.vault.items.has(healthy1.id), true);
  assert.equal(b.vault.items.has(healthy2.id), true);
  assert.equal(b.vault.damaged.has(damaged.id), true);

  b.api.pull = honestPull;
  const r1 = await a.vault.save("note", { title: "Remote 1", body: "r1" });
  const r2 = await a.vault.save("note", { title: "Remote 2", body: "r2" });
  await syncNow(a.vault, a.api);
  const remote1 = user.items.get(r1.id)!;
  const remote2 = user.items.get(r2.id)!;
  const local = await b.vault.save("note", { title: "Local", body: "mine" });
  const honestSync = b.api.sync.bind(b.api);
  b.api.sync = async (since, changes) => {
    const res = await honestSync(since, changes);
    return { applied: res.applied, items: [remote1], nextRevision: remote1.revision, hasMore: true };
  };
  b.api.pull = async (since) => {
    assert.ok(since < remote2.revision, `cursor ${since} skipped remote2 ${remote2.revision}`);
    return { items: [remote2], nextRevision: remote2.revision, hasMore: false };
  };
  await push(b.vault, b.api);
  assert.equal(b.vault.items.has(local.id), true);
  assert.equal(b.vault.items.has(r1.id), true);
  assert.equal(b.vault.items.has(r2.id), true);
});
