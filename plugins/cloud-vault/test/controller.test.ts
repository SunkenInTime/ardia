import assert from "node:assert/strict";
import { test } from "node:test";

import { SESSION_SECRET } from "../src/auth.ts";
import type { CryptoBackend } from "../src/backend.ts";
import { CLIPBOARD_CLEAR_MS, Controller, SETTINGS_KEY, VERIFY_EMAIL } from "../src/controller.ts";
import type { Login } from "../src/items.ts";
import { syncNow } from "../src/sync.ts";
import { STATE_KEY } from "../src/vault.ts";
import type { LocalState } from "../src/vault.ts";
import { PASSWORD, device, gatedBackend, holdReply } from "./devices.ts";
import { FakeServer } from "./fakeServer.ts";
import { backend, clock, fromFetch, memoryClipboard, memorySecrets, memoryStorage } from "./helpers.ts";

const PAGE = "https://github.com/login";
const EMAIL = "setup@example.com";
const GITHUB = { title: "GitHub", username: "octo", password: "gh-pass", urls: ["https://github.com"], totp: "JBSWY3DPEHPK3PXP" };
const SITE = (title: string, password: string) => ({ title, username: "me", password, urls: ["https://bank.example"] });

type Disk = { secrets: ReturnType<typeof memorySecrets>; storage: ReturnType<typeof memoryStorage> };
type AppOptions = { crypto?: CryptoBackend; time?: ReturnType<typeof clock>; disk?: Disk; fetch?: (request: Request) => Promise<Response> };

function app(server: FakeServer, options: AppOptions = {}) {
  const time = options.time ?? clock();
  const clipboard = memoryClipboard();
  const disk = { secrets: options.disk?.secrets ?? memorySecrets(), storage: options.disk?.storage ?? memoryStorage() };
  const active = { url: PAGE as string | null };
  const controller = new Controller({ http: fromFetch(options.fetch ?? server.fetch), backend: options.crypto ?? backend, ...disk, clipboard, activeUrl: () => active.url, now: time.now });
  return { controller, time, clipboard, active, disk, ...disk };
}

async function started(server: FakeServer, options: AppOptions = {}) {
  const parts = app(server, options);
  await parts.controller.start();
  if (parts.controller.phase === "signedOut") await parts.controller.configure("https://vault.test");
  return parts;
}

async function signedUp(server: FakeServer, email = "me@example.com", options: AppOptions = {}) {
  const parts = await started(server, options);
  await parts.controller.signUp(email, PASSWORD);
  assert.equal(parts.controller.error, null);
  return parts;
}

async function account(server: FakeServer, email: string, notes: string[] = []) {
  const { controller } = await started(server);
  await controller.signUp(email, PASSWORD);
  for (const title of notes) await controller.save("note", { title, body: "x" });
  await controller.signOut();
}

const stateOf = (disk: Disk) => disk.storage.data.get(STATE_KEY) as LocalState | null | undefined;

test("sign up creates the vault, then save, search, copy and fill work end to end", async () => {
  const server = new FakeServer();
  const { controller, clipboard, time } = await signedUp(server);
  assert.equal(controller.phase, "unlocked");
  const saved = await controller.save("login", { title: "GitHub", username: "octo", password: "gh-pass", urls: ["https://github.com"], totp: "JBSWY3DPEHPK3PXP" });
  assert.ok(saved);
  assert.equal(controller.view().pending, 0);
  assert.deepEqual(
    controller.list("git").map((summary) => summary.title),
    ["GitHub"],
  );
  assert.equal(controller.bestFor("https://github.com/session")?.id, saved.id);
  assert.equal(controller.bestFor("https://gitlab.com"), null);
  assert.ok(await controller.copy(saved.id, "password"));
  assert.equal(clipboard.state.text, "gh-pass");
  assert.match(controller.view().notice ?? "", /clears in 30 seconds/);
  assert.ok(await controller.copy(saved.id, "totp"));
  assert.match(clipboard.state.text ?? "", /^\d{6}$/);
  time.advance(CLIPBOARD_CLEAR_MS + 1);
  await controller.tick();
  assert.equal(clipboard.state.text, "");
  assert.equal(controller.view().notice, null);
  const fill = await controller.broker.fill({ url: "https://github.com/login", frameId: 0, tabActive: true, document: "doc-0123456789abcdef" }, saved.id);
  assert.equal(fill.ok && fill.password, "gh-pass");
  assert.ok(((controller.item(saved.id)?.data as Login).lastUsedAt ?? 0) > 0);
});

test("the clipboard is left alone when something else was copied over it", async () => {
  const server = new FakeServer();
  const { controller, clipboard, time } = await signedUp(server);
  const saved = await controller.save("login", { title: "Mail", username: "me", password: "mail-pass", urls: ["https://mail.example"] });
  await controller.copy(saved!.id, "password");
  clipboard.state.text = "something the user copied";
  time.advance(CLIPBOARD_CLEAR_MS + 1);
  await controller.tick();
  assert.equal(clipboard.state.text, "something the user copied");
});

test("idle time locks the vault, wipes captures, and unlocking needs the master password", async () => {
  const server = new FakeServer();
  const { controller, time } = await signedUp(server);
  controller.broker.capture({ url: "https://github.com/login", frameId: 0, tabActive: true, document: "doc-0123456789abcdef" }, "octo", "captured-pass");
  assert.equal(controller.view().captures.length, 1);
  time.advance(16 * 60 * 1000);
  await controller.tick();
  assert.equal(controller.phase, "locked");
  assert.equal(controller.view().captures.length, 0);
  assert.deepEqual(controller.list(""), []);
  await controller.unlock("wrong master password");
  assert.equal(controller.phase, "locked");
  assert.match(controller.error ?? "", /wrong/);
  await controller.unlock(PASSWORD);
  assert.equal(controller.phase, "unlocked");
});

test("a restart restores the session from secrets but starts locked", async () => {
  const server = new FakeServer();
  const first = await signedUp(server);
  await first.controller.save("note", { title: "Kept", body: "across restarts" });
  const second = app(server, { disk: first });
  await second.controller.start();
  assert.equal(second.controller.phase, "locked");
  assert.equal(second.controller.view().email, "me@example.com");
  await second.controller.unlock(PASSWORD);
  assert.deepEqual(
    second.controller.list("").map((summary) => summary.title),
    ["Kept"],
  );
  const settings = (await first.storage.get(SETTINGS_KEY)) as { server: string };
  assert.equal(settings.server, "https://vault.test");
});

test("a second device signs in, adopts the vault key and sees the same items", async () => {
  const server = new FakeServer();
  const first = await signedUp(server);
  await first.controller.save("card", { title: "Visa", number: "4111111111111111", expiry: "12/29", code: "123" });
  const second = app(server);
  await second.controller.start();
  await second.controller.configure("https://vault.test");
  await second.controller.signIn("ME@example.com", PASSWORD);
  assert.equal(second.controller.error, null);
  const [card] = second.controller.list("visa");
  assert.equal(card.subtitle, "•••• 1111");
  assert.ok(await second.controller.copy(card.id, "number"));
  assert.equal(second.clipboard.state.text, "4111111111111111");
  assert.deepEqual(await second.controller.devices(), [{ id: "d1", createdAt: "", expiresAt: "", userAgent: null, current: true }]);
});

test("captured logins save as new items or update the matching one", async () => {
  const server = new FakeServer();
  const { controller } = await signedUp(server);
  const existing = await controller.save("login", { title: "GitHub", username: "octo", password: "old", urls: ["https://github.com"] });
  const sender = { url: "https://github.com/session", frameId: 0, tabActive: true };
  controller.broker.capture(sender, "octo", "new-pass");
  controller.broker.capture(sender, "second", "other-pass");
  const updated = await controller.saveCapture("https://github.com", "octo");
  assert.equal(updated?.id, existing?.id);
  assert.equal((controller.item(existing!.id)?.data as Login).password, "new-pass");
  const created = await controller.saveCapture("https://github.com", "second");
  assert.deepEqual((created?.data as Login).urls, ["https://github.com"]);
  assert.equal(created?.data.title, "github.com");
  await controller.saveCapture("https://github.com", "second");
  assert.match(controller.error ?? "", /no longer waiting/);
});

test("signing out clears local state and the stored session, and the server must be https", async () => {
  const server = new FakeServer();
  const { controller, secrets, storage } = await signedUp(server);
  await controller.configure("https://elsewhere.test");
  assert.match(controller.error ?? "", /sign out before/);
  await controller.signOut();
  assert.equal(controller.phase, "signedOut");
  assert.equal(secrets.data.size, 0);
  assert.equal(await storage.get("vault"), null);
  await controller.configure("http://vault.example.com");
  assert.match(controller.error ?? "", /https/);
  await controller.configure("http://localhost:3000");
  assert.equal(controller.error, null);
  assert.equal(controller.view().server, "http://localhost:3000");
});

test("generated passwords come from the crypto engine and respect options", async () => {
  const server = new FakeServer();
  const { controller } = await signedUp(server);
  const generated = await controller.generate({ length: 24, symbols: false });
  assert.equal(generated.length, 24);
  assert.match(generated, /^[A-Za-z0-9]+$/);
});

test("filling a login never outranks a real edit made on another device", async () => {
  const server = new FakeServer();
  const first = await signedUp(server);
  const saved = await first.controller.save("login", { title: "GitHub", username: "octo", password: "old-pass", urls: ["https://github.com"] });
  const second = app(server);
  await second.controller.start();
  await second.controller.configure("https://vault.test");
  await second.controller.signIn("me@example.com", PASSWORD);
  second.time.advance(60_000);
  const login = second.controller.item(saved!.id)?.data as Login;
  await second.controller.vault!.save("login", { ...login, password: "new-pass" }, saved!.id);
  first.time.advance(120_000);
  const fill = await first.controller.broker.fill({ url: "https://github.com/login", frameId: 0, tabActive: true, document: "doc-0123456789abcdef" }, saved!.id);
  assert.equal(fill.ok, true);
  const used = first.controller.item(saved!.id)?.data as Login;
  assert.equal(used.updatedAt, login.updatedAt);
  assert.ok((used.lastUsedAt ?? 0) > login.updatedAt);
  await first.controller.sync();
  await second.controller.sync();
  assert.equal((second.controller.item(saved!.id)?.data as Login).password, "new-pass");
  await first.controller.sync();
  assert.equal((first.controller.item(saved!.id)?.data as Login).password, "new-pass");
});

test("an idle vault refuses to fill and locks itself even when the companion stops ticking", async () => {
  const server = new FakeServer();
  const { controller, time } = await signedUp(server);
  const saved = await controller.save("login", { title: "GitHub", username: "octo", password: "gh-pass", urls: ["https://github.com"] });
  time.advance(16 * 60 * 1000);
  const sender = { url: "https://github.com/login", frameId: 0, tabActive: true, document: "doc-0123456789abcdef" };
  assert.deepEqual(await controller.broker.fill(sender, saved!.id), { ok: false, reason: "Cloud Vault is locked" });
  assert.equal(controller.phase, "locked");
  assert.equal(controller.vault?.vaultKey, null);
});

test("a device keeps the key settings it proved with the master password, not what the key endpoint claims", async () => {
  const server = new FakeServer();
  await signedUp(server);
  const tampering = async (request: Request): Promise<Response> => {
    const response = await server.fetch(request);
    if (request.method !== "GET" || new URL(request.url).pathname !== "/api/v1/vault/key" || response.status !== 200) return response;
    const body = (await response.json()) as { kdf: { iterations: number } };
    return new Response(JSON.stringify({ ...body, kdf: { ...body.kdf, iterations: 700_000 } }), { status: 200, headers: { "content-type": "application/json" } });
  };
  const second = app(server, { fetch: tampering });
  await second.controller.start();
  await second.controller.configure("https://vault.test");
  await second.controller.signIn("me@example.com", PASSWORD);
  assert.equal(second.controller.error, null);
  assert.equal(second.controller.vault?.state.key?.kdf.iterations, 600_000);
  second.controller.lock();
  await second.controller.unlock(PASSWORD);
  assert.equal(second.controller.phase, "unlocked");
});

test("an expired session asks to sign in again and keeps every unsynced edit until it does", async () => {
  const server = new FakeServer();
  const { controller, storage } = await signedUp(server);
  const kept = await controller.save("login", { title: "GitHub", username: "octo", password: "v1", urls: ["https://github.com"] });
  server.expireSessions();
  const offline = await controller.save("note", { title: "While expired", body: "queued" });
  await controller.save("login", { ...(controller.item(kept!.id)!.data as Login), password: "v2" }, kept!.id);
  assert.equal(controller.view().sessionExpired, true);
  assert.equal(controller.view().error, null);
  assert.equal(controller.view().pending, 2);
  assert.equal(controller.phase, "unlocked");
  await controller.reauthenticate("not the master password");
  assert.match(controller.error ?? "", /wrong/);
  assert.equal(controller.view().sessionExpired, true);
  assert.equal(controller.view().pending, 2);
  controller.lock();
  await controller.reauthenticate(PASSWORD);
  assert.equal(controller.error, null);
  assert.equal(controller.phase, "unlocked");
  assert.equal(controller.view().sessionExpired, false);
  assert.equal(controller.view().pending, 0);
  const user = server.user("me@example.com");
  assert.equal(user.items.get(offline!.id)?.version, 1);
  assert.equal(user.items.get(kept!.id)?.version, 2);
  assert.ok(await storage.get("vault"));
  const other = app(server);
  await other.controller.start();
  await other.controller.configure("https://vault.test");
  await other.controller.signIn("me@example.com", PASSWORD);
  assert.equal((other.controller.item(kept!.id)?.data as Login).password, "v2");
  assert.equal(other.controller.item(offline!.id)?.data.title, "While expired");
});

test("signing in again refuses a different account and keeps this vault", async () => {
  const server = new FakeServer();
  const { controller, secrets } = await signedUp(server);
  const before = await secrets.get(SESSION_SECRET);
  await controller.save("note", { title: "Mine", body: "x" });
  const stranger = app(server);
  await stranger.controller.start();
  await stranger.controller.configure("https://vault.test");
  await stranger.controller.signUp("stranger@example.com", PASSWORD);
  server.expireSessions();
  await controller.sync();
  assert.equal(controller.view().sessionExpired, true);
  controller.settings.email = "stranger@example.com";
  await controller.reauthenticate(PASSWORD);
  assert.match(controller.error ?? "", /different account/);
  assert.equal(await secrets.get(SESSION_SECRET), before);
  assert.equal(controller.view().sessionExpired, true);
  assert.deepEqual(
    controller.list("").map((summary) => summary.title),
    ["Mine"],
  );
});

test("a vault key the server refuses until the email is verified is never kept, so every device ends up on the server's key", async () => {
  const server = new FakeServer();
  server.unverified.add(EMAIL);
  const a = await started(server);
  await a.controller.signUp(EMAIL, PASSWORD);
  assert.equal(a.controller.error, VERIFY_EMAIL);
  assert.equal(a.controller.phase, "signedOut");
  assert.equal(stateOf(a.disk)?.key ?? null, null);
  assert.equal(a.disk.secrets.data.has(SESSION_SECRET), false);
  assert.equal(server.user(EMAIL).key, null);

  const restarted = await started(server, { disk: a.disk });
  assert.equal(restarted.controller.phase, "signedOut");
  await restarted.controller.unlock(PASSWORD);
  assert.match(restarted.controller.error ?? "", /sign in first/);
  const requests = server.seen.length;
  await restarted.controller.sync();
  assert.equal(server.seen.length, requests);

  await restarted.controller.signIn(EMAIL, PASSWORD);
  assert.equal(restarted.controller.error, VERIFY_EMAIL);
  assert.equal(restarted.controller.phase, "signedOut");

  server.unverified.delete(EMAIL);
  await restarted.controller.signIn(EMAIL, PASSWORD);
  assert.equal(restarted.controller.error, null);
  assert.equal(restarted.controller.phase, "unlocked");
  const uploaded = server.user(EMAIL).key;
  assert.ok(uploaded);
  assert.equal(stateOf(restarted.disk)?.key?.wrappedKey, uploaded.wrappedKey);
  const saved = await restarted.controller.save("login", { title: "Bank", username: "me", password: "from-a", urls: ["https://bank.example"] });
  assert.ok(saved);

  const b = await started(server);
  await b.controller.signIn(EMAIL, PASSWORD);
  assert.equal(b.controller.error, null);
  assert.equal(stateOf(b.disk)?.key?.wrappedKey, uploaded.wrappedKey);
  assert.equal((b.controller.item(saved.id)?.data as Login).password, "from-a");
});

test("when another device uploads the vault key first, signing in adopts that key instead of keeping a second one", async () => {
  const server = new FakeServer();
  const first = await started(server);
  await first.controller.signUp(EMAIL, PASSWORD);
  const winner = server.user(EMAIL).key!;
  const saved = await first.controller.save("login", { title: "Mail", username: "me", password: "from-first", urls: ["https://mail.example"] });
  assert.ok(saved);
  let hidden = true;
  const racing = async (request: Request) => {
    const url = new URL(request.url);
    if (hidden && url.pathname === "/api/v1/vault/key" && request.method === "GET") {
      hidden = false;
      return new Response(JSON.stringify({ error: "no key" }), { status: 404 });
    }
    return server.fetch(request);
  };
  const second = await started(server, { fetch: racing });
  await second.controller.signIn(EMAIL, PASSWORD);
  assert.equal(second.controller.error, null);
  assert.equal(second.controller.phase, "unlocked");
  assert.deepEqual(server.user(EMAIL).key, winner);
  assert.equal(stateOf(second.disk)?.key?.wrappedKey, winner.wrappedKey);
  assert.equal((second.controller.item(saved.id)?.data as Login).password, "from-first");
});

test("locking while a verification code is computed keeps it off the clipboard", async () => {
  const gate = gatedBackend();
  const { controller, clipboard } = await signedUp(new FakeServer(), "totp@example.com", { crypto: gate.backend });
  const saved = (await controller.save("login", GITHUB))!;
  clipboard.state.text = "before";
  gate.hold("hmac");
  const copying = controller.copy(saved.id, "totp");
  const held = await gate.next("hmac");
  controller.lock();
  held.release();
  assert.equal(await copying, false);
  assert.equal(clipboard.state.text, "before");
});

test("locking while a sign-in is fetching the vault key leaves the vault signed out", async () => {
  const server = new FakeServer();
  const first = await signedUp(server, "midway@example.com");
  await first.controller.signOut();
  const { controller } = app(server);
  await controller.start();
  await controller.configure("https://vault.test");
  const gate = holdReply(server, "/api/v1/vault/key");
  const signing = controller.signIn("midway@example.com", PASSWORD);
  await gate.arrived;
  controller.lock();
  gate.release();
  await signing;
  assert.notEqual(controller.phase, "unlocked");
  assert.equal(controller.vault, null);
});

test("overlapping syncs run one at a time and a late request still gets its own pass", async () => {
  const server = new FakeServer();
  const { controller } = await signedUp(server, "single@example.com");
  server.peakInflight = 0;
  const syncs = server.seen.length;
  await Promise.all([controller.syncQuietly(), controller.syncQuietly(), controller.save("login", GITHUB), controller.syncQuietly()]);
  assert.equal(server.peakInflight, 1);
  assert.equal(controller.view().pending, 0);
  assert.ok(server.seen.length > syncs);
});

test("two sign-ins started together finish one after the other, each with its own account's key", async () => {
  const server = new FakeServer();
  for (const email of ["alice@example.com", "bob@example.com"]) {
    const made = await signedUp(server, email);
    await made.controller.save("note", { title: `${email} note`, body: "x" });
    await made.controller.signOut();
  }
  const { controller, secrets } = app(server);
  await controller.start();
  await controller.configure("https://vault.test");
  const gate = holdReply(server, "/api/v1/vault/key");
  const alice = controller.signIn("alice@example.com", PASSWORD);
  await gate.arrived;
  const bob = controller.signIn("bob@example.com", PASSWORD);
  await Promise.race([bob, new Promise((done) => setTimeout(done, 1500))]);
  gate.release();
  await Promise.all([alice, bob]);
  assert.equal(controller.error, null);
  assert.equal(JSON.parse((await secrets.get(SESSION_SECRET))!).userId, controller.vault?.state.userId);
  assert.equal(controller.phase, "unlocked");
  assert.equal(controller.vault?.state.userId, server.user("bob@example.com").id);
  assert.equal(controller.vault?.state.key?.wrappedKey, server.user("bob@example.com").key?.wrappedKey);
  assert.deepEqual(controller.list("").map((summary) => summary.title), ["bob@example.com note"]);
});

test("a sync still running for one account never reaches or writes into the account signing in next", async () => {
  const server = new FakeServer();
  await account(server, "bob@example.com", ["bob 1", "bob 2", "bob 3"]);
  const { controller } = await started(server);
  await controller.signUp("alice@example.com", PASSWORD);
  await controller.save("note", { title: "alice synced", body: "x" });
  const alice = controller.vault!;
  const aliceToken = controller.api.token;
  const epoch = controller.epoch;
  let reached: () => void = () => {};
  const arrived = new Promise<void>((done) => (reached = done));
  server.beforeReply = async (path) => {
    if (path !== "/api/v1/vault/items") return;
    server.beforeReply = null;
    reached();
    while (controller.epoch === epoch && controller.api.token === aliceToken) await new Promise((done) => setImmediate(done));
  };
  const saving = controller.save("note", { title: "alice secret", body: "only alice" });
  await arrived;
  const secretId = Object.keys(alice.state.pending)[0]!;
  const aliceCursor = alice.state.cursor;
  await Promise.all([saving, controller.signIn("bob@example.com", PASSWORD)]);
  const owner = (token: string) => server.sessions.get(token);
  for (const entry of server.seen.filter((seen) => seen.path.startsWith("/api/v1/vault/"))) {
    if (entry.body.includes(secretId)) assert.equal(owner(entry.token), "alice@example.com");
  }
  assert.equal(server.user("bob@example.com").items.has(secretId), false);
  assert.equal(alice.state.userId, server.user("alice@example.com").id);
  assert.equal(alice.state.cursor, aliceCursor);
  assert.ok(Object.keys(alice.state.envelopes).every((id) => server.user("alice@example.com").items.has(id)));
  assert.equal(controller.vault?.state.userId, server.user("bob@example.com").id);
  assert.deepEqual(controller.list("").map((summary) => summary.title).sort(), ["bob 1", "bob 2", "bob 3"]);
});

for (const flow of ["signIn", "signUp"] as const) {
  test(`locking while ${flow} derives the master key keeps the vault locked and stores no session`, async () => {
    const server = new FakeServer();
    const email = `${flow.toLowerCase()}-lock@example.com`;
    if (flow === "signIn") await account(server, email);
    const gate = gatedBackend();
    const { controller, secrets } = await started(server, { crypto: gate.backend });
    const sessions = server.sessions.size;
    gate.hold("pbkdf2");
    const pending = flow === "signIn" ? controller.signIn(email, PASSWORD) : controller.signUp(email, PASSWORD);
    const held = await gate.next("pbkdf2");
    controller.lock();
    held.release();
    await pending;
    assert.notEqual(controller.phase, "unlocked");
    assert.equal(controller.vault, null);
    assert.equal(controller.api.token, null);
    assert.equal(await secrets.get(SESSION_SECRET), null);
    assert.equal(server.sessions.size, sessions);
    if (flow === "signUp") assert.equal(server.users.has(email), false);
  });
}

test("locking while signing in again leaves the stored session and token exactly as they were", async () => {
  const server = new FakeServer();
  const gate = gatedBackend();
  const { controller, secrets } = await started(server, { crypto: gate.backend });
  await controller.signUp("again@example.com", PASSWORD);
  server.expireSessions();
  await controller.sync();
  assert.equal(controller.view().sessionExpired, true);
  const stored = await secrets.get(SESSION_SECRET);
  const token = controller.api.token;
  gate.hold("pbkdf2");
  const again = controller.reauthenticate(PASSWORD);
  const held = await gate.next("pbkdf2");
  controller.lock();
  held.release();
  await again;
  assert.equal(controller.phase, "locked");
  assert.equal(controller.vault?.vaultKey, null);
  assert.equal(await secrets.get(SESSION_SECRET), stored);
  assert.equal(controller.api.token, token);
  assert.equal(controller.view().sessionExpired, true);
});

test("recording a fill during a pull keeps the remote password and never brings back a deleted login", async () => {
  const server = new FakeServer();
  const gate = gatedBackend();
  const time = clock();
  const email = "touch@example.com";
  const { controller } = await started(server, { crypto: gate.backend, time });
  await controller.signUp(email, PASSWORD);
  const changed = (await controller.save("login", SITE("Bank", "old-pass")))!;
  const gone = (await controller.save("login", SITE("Retired", "gone-pass")))!;
  const other = await device(server, email, false, time);
  await syncNow(other.vault, other.api);
  time.advance(1000);
  await other.vault.save("login", { ...(other.vault.items.get(changed.id)!.data as Login), password: "new-remote" }, changed.id);
  await other.vault.remove(gone.id);
  await syncNow(other.vault, other.api);
  time.advance(1000);
  gate.hold("open");
  const syncing = controller.sync();
  const held = await gate.next("open");
  const touching = Promise.all([controller.markUsed(changed.id), controller.markUsed(gone.id)]);
  held.release();
  await Promise.all([syncing, touching]);
  await controller.sync();
  const kept = controller.item(changed.id)?.data as Login;
  assert.equal(kept.password, "new-remote");
  assert.equal(kept.lastUsedAt, time.now());
  assert.equal(controller.item(gone.id), null);
  assert.equal(server.user(email).items.get(gone.id)?.deleted, true);
  await syncNow(other.vault, other.api);
  assert.equal((other.vault.items.get(changed.id)?.data as Login).password, "new-remote");
  assert.equal(other.vault.items.has(gone.id), false);
});

for (const reader of ["list", "item", "view"] as const) {
  test(`an idle vault with a suspended companion locks the moment ${reader}() is called`, async () => {
    const server = new FakeServer();
    const { controller, clipboard, time } = await started(server);
    await controller.signUp(`${reader}-idle@example.com`, PASSWORD);
    const saved = (await controller.save("login", SITE("Bank", "secret-pass")))!;
    assert.ok(await controller.copy(saved.id, "password"));
    time.advance(CLIPBOARD_CLEAR_MS + 1);
    assert.equal(controller.list("").length, 1);
    await new Promise((done) => setImmediate(done));
    assert.equal(clipboard.state.text, "");
    assert.ok(await controller.copy(saved.id, "password"));
    time.advance(16 * 60 * 1000);
    if (reader === "list") assert.deepEqual(controller.list(""), []);
    if (reader === "item") assert.equal(controller.item(saved.id), null);
    if (reader === "view") assert.equal(controller.view().phase, "locked");
    assert.equal(controller.phase, "locked");
    assert.equal(controller.vault?.vaultKey, null);
    assert.equal(controller.vault?.items.size, 0);
    await new Promise((done) => setImmediate(done));
    assert.equal(clipboard.state.text, "");
  });
}

test("changing the server while a sign-in is in flight never sends that sign-in's token to the new server", async () => {
  const first = new FakeServer();
  const second = new FakeServer();
  await account(first, "move@example.com");
  const routed = (request: Request) => (new URL(request.url).host === "first.test" ? first : second).fetch(request);
  const { controller } = app(first, { fetch: routed });
  await controller.start();
  await controller.configure("https://first.test");
  const gate = holdReply(first, "/api/auth/sign-in/email");
  const signing = controller.signIn("move@example.com", PASSWORD);
  await gate.arrived;
  const moving = controller.configure("https://second.test");
  gate.release();
  await Promise.all([signing, moving]);
  assert.deepEqual(second.seen.filter((entry) => entry.token), []);
  assert.equal(controller.phase, "unlocked");
  assert.equal(controller.api.server, "https://first.test");
  assert.equal(controller.vault?.state.server, "https://first.test");
});
