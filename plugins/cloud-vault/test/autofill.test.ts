import assert from "node:assert/strict";
import { test } from "node:test";

import { relay, senderOf } from "../ext/relay.js";
import { AutofillBroker, checkSender } from "../src/autofill.ts";
import { handleMessage } from "../src/bridge.ts";
import type { BridgeMessage } from "../src/bridge.ts";
import { Controller } from "../src/controller.ts";
import { normalizePayload } from "../src/items.ts";
import type { VaultItem } from "../src/items.ts";
import { CryptoQueue, JOB_TIMEOUT_MS } from "../src/rpc.ts";
import { FakeServer } from "./fakeServer.ts";
import { backend, clock, fromFetch, memoryClipboard, memorySecrets, memoryStorage } from "./helpers.ts";
import { Page, settle } from "./page.ts";

const PAGE = "https://github.com/login";

function login(id: string, username: string, password: string, urls: string[], totp?: string): VaultItem {
  return { id, kind: "login", version: 1, revision: 1, data: normalizePayload("login", { title: id, username, password, urls, totp }, 1) };
}

function broker(options: { unlocked?: boolean; active?: string | null } = {}) {
  const used: string[] = [];
  const items = [
    login("gh", "octo", "gh-pass", ["https://github.com"], "JBSWY3DPEHPK3PXP"),
    login("gh2", "work", "gh-work", ["https://www.github.com"]),
    login("bank", "me", "bank-pass", ["https://bank.example"]),
  ];
  const time = clock();
  const instance = new AutofillBroker({
    unlocked: () => options.unlocked ?? true,
    activeUrl: () => (options.active === undefined ? PAGE : options.active),
    logins: () => items,
    totp: async () => "123456",
    markUsed: async (id) => {
      used.push(id);
    },
    epoch: () => 0,
    now: time.now,
  });
  return { instance, used, items };
}

const top = (url = PAGE) => ({ url, frameId: 0, tabActive: true });

test("only the top frame of the active https tab may ask", () => {
  assert.deepEqual(checkSender(top(), PAGE), { ok: true, origin: "https://github.com" });
  assert.equal(checkSender({ ...top(), frameId: 3 }, PAGE).ok, false);
  assert.equal(checkSender({ ...top(), tabActive: false }, PAGE).ok, false);
  assert.equal(checkSender(top("http://github.com/login"), "http://github.com/login").ok, false);
  assert.equal(checkSender(top("https://evil.example"), PAGE).ok, false);
  assert.equal(checkSender(top(), null).ok, false);
  assert.equal(checkSender(null, PAGE).ok, false);
  assert.equal(checkSender(top("http://localhost:3000"), "http://localhost:3000/").ok, true);
});

test("a query lists matching logins by name only, never their secrets", () => {
  const { instance } = broker();
  const answer = instance.query(top());
  assert.equal(answer.ok, true);
  assert.deepEqual(answer.ok && answer.candidates.map((candidate) => [candidate.id, candidate.username, candidate.tier]), [
    ["gh", "octo", "exact"],
    ["gh2", "work", "host"],
  ]);
  assert.doesNotMatch(JSON.stringify(answer), /gh-pass|gh-work|JBSW/);
  assert.equal(broker({ unlocked: false }).instance.query(top()).ok, false);
  assert.equal(broker({ active: "https://other.example" }).instance.query(top()).ok, false);
  assert.equal(instance.query({ url: PAGE }).ok, false);
});

test("fill returns the login and its current code only for a login saved for this site", async () => {
  const { instance, used } = broker();
  assert.deepEqual(await instance.fill(top(), "gh"), { ok: true, username: "octo", password: "gh-pass", totp: "123456" });
  assert.deepEqual(await instance.fill(top(), "gh2"), { ok: true, username: "work", password: "gh-work", totp: null });
  assert.equal((await instance.fill(top(), "bank")).ok, false);
  assert.equal((await instance.fill({ ...top(), frameId: 1 }, "gh")).ok, false);
  assert.deepEqual(used, ["gh", "gh2"]);
});

test("captured logins are offered as new, as updates, or ignored when already saved", () => {
  const { instance } = broker();
  assert.deepEqual(instance.capture(top(), "octo", "gh-pass"), { ok: true, saved: "known" });
  assert.deepEqual(instance.capture(top(), "octo", "rotated"), { ok: true, saved: "update" });
  assert.deepEqual(instance.capture(top(), "newbie", "pw"), { ok: true, saved: "new" });
  assert.equal(instance.capture(top(), "x", "").ok, false);
  assert.equal(instance.captures.length, 2);
  assert.equal(instance.captures.find((capture) => capture.username === "octo")?.updates, "gh");
  for (let n = 0; n < 5; n++) instance.capture(top(), `user${n}`, "pw");
  assert.equal(instance.captures.length, 3);
  const taken = instance.takeCapture("https://github.com", "user4");
  assert.equal(taken?.password, "pw");
  assert.equal(instance.takeCapture("https://github.com", "user4"), null);
  const kept = instance.captures[0];
  instance.clear();
  assert.equal(kept.password, "");
  assert.equal(instance.captures.length, 0);
});

test("crypto jobs wait for the companion, go to one waiting client and settle from that client only", async () => {
  const replies: [number, number, unknown][] = [];
  const time = clock();
  const queue = new CryptoQueue((client, requestId, payload) => replies.push([client, requestId, payload]), time.now);
  const first = queue.call("random", { length: 4 });
  assert.equal(replies.length, 0);
  queue.wait(7, 100);
  assert.deepEqual(replies[0], [7, 100, { id: 1, op: "random", args: { length: 4 } }]);
  queue.result(8, { id: 1, ok: true, result: "forged" });
  queue.result(7, { id: 1, ok: true, result: "AQID" });
  assert.equal(await first, "AQID");
  queue.wait(7, 101);
  const failing = queue.call("open", {});
  queue.result(7, { id: 2, ok: false, error: "the envelope failed authentication" });
  await assert.rejects(failing, /failed authentication/);
  queue.wait(7, 102);
  const dropped = queue.call("seal", {});
  queue.disconnected(7);
  await assert.rejects(dropped, /disconnected/);
  const stale = queue.call("hkdf", {});
  time.advance(JOB_TIMEOUT_MS + 1);
  queue.expire();
  await assert.rejects(stale, /isn't answering/);
  assert.equal(queue.ready, false);
});

const SENDER = { url: "https://github.com/login", frameId: 0, tabActive: true };

async function unlockedController() {
  const server = new FakeServer();
  const time = clock();
  const controller = new Controller({
    http: fromFetch(server.fetch),
    backend,
    secrets: memorySecrets(),
    storage: memoryStorage(),
    clipboard: memoryClipboard(),
    activeUrl: () => "https://github.com/login",
    now: time.now,
  });
  await controller.start();
  await controller.configure("https://vault.test");
  await controller.signUp("bridge@example.com", "correct horse battery staple");
  const saved = await controller.save("login", { title: "GitHub", username: "octo", password: "gh-pass", urls: ["https://github.com"] });
  return { controller, saved: saved!, time };
}

function harness() {
  const replies: [number, number, unknown][] = [];
  const notices: string[] = [];
  const queue = new CryptoQueue((client, requestId, payload) => replies.push([client, requestId, payload]));
  const out = { reply: (client: number, requestId: number, payload: unknown) => replies.push([client, requestId, payload]), notify: (title: string) => notices.push(title) };
  return { replies, notices, queue, out };
}

const message = (topic: string, payload: unknown, source: BridgeMessage["source"] = "background", requestId: number | null = 1): BridgeMessage => ({
  client: 4,
  topic,
  payload,
  source,
  requestId,
});

test("the plugin refuses every request that didn't come from its companion's background", async () => {
  const { controller, saved } = await unlockedController();
  const { replies, queue, out } = harness();
  await handleMessage(message("autofill.fill", { sender: SENDER, itemId: saved.id }, "content"), controller, queue, out);
  await handleMessage(message("crypto.wait", {}, "content", 9), controller, queue, out);
  assert.deepEqual(replies, [
    [4, 1, { ok: false, reason: "Cloud Vault only answers its companion" }],
    [4, 9, { ok: false, reason: "Cloud Vault only answers its companion" }],
  ]);
  assert.equal(queue.ready, false);
});

test("background requests query, fill and capture through the broker", async () => {
  const { controller, saved } = await unlockedController();
  const { replies, notices, queue, out } = harness();
  await handleMessage(message("autofill.query", { sender: SENDER }), controller, queue, out);
  await handleMessage(message("autofill.fill", { sender: SENDER, itemId: saved.id }, "background", 2), controller, queue, out);
  await handleMessage(message("autofill.capture", { sender: SENDER, username: "new", password: "pw" }, "background", 3), controller, queue, out);
  await handleMessage(message("nonsense", {}, "background", 4), controller, queue, out);
  assert.deepEqual((replies[0][2] as { candidates: { id: string }[] }).candidates.map((candidate) => candidate.id), [saved.id]);
  assert.deepEqual(replies[1][2], { ok: true, username: "octo", password: "gh-pass", totp: null });
  assert.deepEqual(replies[2][2], { ok: true, saved: "new" });
  assert.equal((replies[3][2] as { ok: boolean }).ok, false);
  assert.deepEqual(notices, ["Save login?"]);
  await handleMessage(message("crypto.wait", {}, "background", 5), controller, queue, out);
  assert.equal(queue.ready, true);
});

test("ticks from the companion drive idle lock", async () => {
  const { controller, time } = await unlockedController();
  const { queue, out } = harness();
  time.advance(16 * 60 * 1000);
  await handleMessage(message("tick", {}, "background", null), controller, queue, out);
  assert.equal(controller.phase, "locked");
});

test("the companion stamps each page request with the browser's own sender facts", async () => {
  assert.deepEqual(senderOf({ url: "https://github.com/login", origin: "https://github.com", frameId: 0 }, true), SENDER);
  assert.equal(senderOf({ url: "https://github.com/login", origin: "https://evil.example", frameId: 0 }, true), null);
  assert.equal(senderOf({ url: "not a url", frameId: 0 }, true), null);
  assert.deepEqual(senderOf({ url: "https://x.example/" }, false), { url: "https://x.example/", frameId: -1, tabActive: false });
  const requests: [string, unknown][] = [];
  const handle = relay({
    request: async (topic: string, payload: unknown) => {
      requests.push([topic, payload]);
      return { ok: true };
    },
    focused: async () => true,
  });
  const tab = { active: true, windowId: 1 };
  await handle({ type: "fill", itemId: "abc", url: "https://evil.example" }, { url: "https://github.com/login", frameId: 0, tab });
  await handle({ type: "capture", username: "octo", password: "p".repeat(9000) }, { url: "https://github.com/login", frameId: 0, tab });
  assert.deepEqual(await handle({ type: "steal" }, { url: "https://github.com/login", frameId: 0, tab }), { ok: false, reason: "unknown request" });
  assert.deepEqual(await handle({ type: "activity" }, { url: "https://github.com/login", frameId: 0, tab }), { ok: false, reason: "unknown request" });
  assert.deepEqual(requests[0], ["autofill.fill", { sender: SENDER, itemId: "abc" }]);
  assert.equal(((requests[1][1] as { password: string }).password).length, 4096);
  assert.deepEqual(await handle(null, { url: "https://github.com", frameId: 0, tab }), { ok: false, reason: "unknown request" });
});

const ORIGIN = "https://bank.example";
const CANDIDATES = { ok: true, candidates: [{ id: "bank", title: "Bank", username: "octo" }] };

function twoForms() {
  const page = new Page(ORIGIN);
  const a = page.form();
  const b = page.form();
  const fields = { aUser: page.input(a, "text"), aPass: page.input(a, "password"), bUser: page.input(b, "text"), bPass: page.input(b, "password") };
  return { page, ...fields };
}

async function pickFrom(page: Page): Promise<(answer: unknown) => void> {
  let deliver: (answer: unknown) => void = () => {};
  page.answer = async (message) => (message.type === "query" ? CANDIDATES : new Promise((done) => (deliver = done)));
  page.picker().children[0]!.click();
  await settle();
  page.picker().children[0]!.click();
  await settle();
  return (answer) => deliver(answer);
}

test("a picked login lands only in the form that asked, even when focus moves before the reply", async () => {
  const { page, aUser, aPass, bUser, bPass } = twoForms();
  page.focus(aPass);
  const deliver = await pickFrom(page);
  page.focus(bPass);
  deliver({ ok: true, username: "octo", password: "secret", totp: null });
  await settle();
  assert.deepEqual([aUser.value, aPass.value, bUser.value, bPass.value], ["", "", "", ""]);
});

test("a picked login fills the form it was picked for when nothing moved", async () => {
  const { page, aUser, aPass, bUser, bPass } = twoForms();
  page.focus(aPass);
  const deliver = await pickFrom(page);
  deliver({ ok: true, username: "octo", password: "secret", totp: null });
  await settle();
  assert.deepEqual([aUser.value, aPass.value, bUser.value, bPass.value], ["octo", "secret", "", ""]);
});

test("a picked login is dropped when its form left the page before the reply", async () => {
  const { page, aUser, aPass } = twoForms();
  page.focus(aPass);
  const deliver = await pickFrom(page);
  aPass.parent?.remove();
  deliver({ ok: true, username: "octo", password: "secret", totp: null });
  await settle();
  assert.deepEqual([aUser.value, aPass.value], ["", ""]);
});

test("a command fill only answers its own newest request and never a form focused afterwards", async () => {
  const { page, aUser, aPass, bUser, bPass } = twoForms();
  page.focus(aPass);
  const first = page.send({ type: "identify" }) as { request: number };
  const second = page.send({ type: "identify" }) as { request: number };
  const fill = (request: number) => page.send({ type: "fill", expectOrigin: ORIGIN, request, username: "octo", password: "secret", totp: null });
  fill(first.request);
  assert.deepEqual([aUser.value, aPass.value], ["", ""]);
  fill(second.request);
  assert.deepEqual([aUser.value, aPass.value], ["octo", "secret"]);
  aUser.value = "";
  aPass.value = "";
  page.focus(aPass);
  const third = page.send({ type: "identify" }) as { request: number };
  page.focus(bPass);
  fill(third.request);
  assert.deepEqual([aUser.value, aPass.value, bUser.value, bPass.value], ["", "", "", ""]);
});

test("a fill whose code is still being made is refused if the vault locks or the tab moves meanwhile", async () => {
  const item: VaultItem = { id: "gh", kind: "login", version: 1, revision: 1, data: normalizePayload("login", { title: "GitHub", username: "octo", password: "gh-pass", urls: ["https://github.com"], totp: "JBSWY3DPEHPK3PXP" }, 1) };
  const state = { epoch: 0, unlocked: true, url: PAGE as string | null };
  let finish: (code: string) => void = () => {};
  const broker = new AutofillBroker({
    unlocked: () => state.unlocked,
    activeUrl: () => state.url,
    logins: () => [item],
    totp: () => new Promise<string>((done) => (finish = done)),
    markUsed: async () => {},
    epoch: () => state.epoch,
    now: () => 1,
  });
  const locked = broker.fill(top(), "gh");
  state.epoch++;
  state.unlocked = false;
  finish("123456");
  assert.deepEqual(await locked, { ok: false, reason: "Cloud Vault locked before the fill finished" });
  state.unlocked = true;
  const moved = broker.fill(top(), "gh");
  state.url = "https://evil.example/";
  finish("123456");
  assert.equal((await moved).ok, false);
  state.url = PAGE;
  const fine = broker.fill(top(), "gh");
  finish("654321");
  assert.deepEqual(await fine, { ok: true, username: "octo", password: "gh-pass", totp: "654321" });
});

test("in-form type=button and form-less JS logins capture after trusted password input, while unrelated or unedited fields do not", () => {
  const page = new Page(ORIGIN);
  const form = page.form();
  const user = page.input(form, "email");
  const pass = page.input(form, "password");
  const jsButton = page.button(form, "button");
  const resetButton = page.button(form, "reset");
  const submitButton = page.button(form, "submit");
  const outsideButton = page.button(page.root, "button");

  user.value = "octo";
  pass.value = "script-set";
  page.clickNode(jsButton);
  page.submitForm(form);
  assert.deepEqual(page.sent, []);

  page.typeInput(pass, "typed-1");
  page.clickNode(outsideButton);
  page.clickNode(resetButton);
  assert.deepEqual(page.sent, []);

  page.clickNode(jsButton);
  assert.deepEqual(structuredClone(page.sent), [{ type: "capture", username: "octo", password: "typed-1" }]);

  page.clickNode(submitButton);
  page.submitForm(form);
  assert.equal(page.sent.length, 1);

  page.typeInput(pass, "typed-2");
  page.clickNode(jsButton);
  assert.deepEqual(structuredClone(page.sent[1]), { type: "capture", username: "octo", password: "typed-2" });

  const spa = new Page(ORIGIN);
  const groupA = spa.group();
  const aUser = spa.input(groupA, "text");
  const aPass = spa.input(groupA, "password");
  const aBtn = spa.button(groupA, "button");
  const groupB = spa.group();
  const bUser = spa.input(groupB, "text");
  const bPass = spa.input(groupB, "password");
  const bActions = spa.group(groupB);
  const bBtn = spa.button(bActions, "button");
  const toolbar = spa.group();
  const helpBtn = spa.button(toolbar, "button");

  aUser.value = "alice";
  spa.typeInput(aPass, "alice-pass");
  bUser.value = "bob";
  spa.typeInput(bPass, "bob-pass");

  spa.clickNode(helpBtn);
  assert.deepEqual(structuredClone(spa.sent), []);

  spa.clickNode(bBtn);
  assert.deepEqual(structuredClone(spa.sent), [{ type: "capture", username: "bob", password: "bob-pass" }]);

  spa.clickNode(aBtn);
  assert.deepEqual(structuredClone(spa.sent[1]), { type: "capture", username: "alice", password: "alice-pass" });

  const nested = new Page(ORIGIN);
  const cardA = nested.group();
  const cardAUser = nested.input(cardA, "email");
  const cardAPw = nested.input(cardA, "password");
  cardAUser.value = "other@example.com";
  nested.typeInput(cardAPw, "other-pass");

  const cardB = nested.group();
  const cardBUser = nested.input(cardB, "email");
  const pwRow = nested.group(cardB);
  const cardBPw = nested.input(pwRow, "password");
  const cardBBtn = nested.button(pwRow, "button");
  cardBUser.value = "nested@example.com";
  nested.typeInput(cardBPw, "nested-pass");
  nested.clickNode(cardBBtn);
  assert.deepEqual(structuredClone(nested.sent), [{ type: "capture", username: "nested@example.com", password: "nested-pass" }]);

  const pwOnly = nested.group();
  const soloRow = nested.group(pwOnly);
  const soloPw = nested.input(soloRow, "password");
  const soloBtn = nested.button(soloRow, "button");
  nested.typeInput(soloPw, "solo-pass");
  nested.clickNode(soloBtn);
  assert.deepEqual(structuredClone(nested.sent[1]), { type: "capture", username: "", password: "solo-pass" });

  const searchPage = new Page(ORIGIN);
  const appShell = searchPage.group();
  const searchBar = searchPage.group(appShell);
  const searchInput = searchPage.input(searchBar, "text");
  searchInput.value = "my search query";
  const unlockCard = searchPage.group(appShell);
  const unlockPw = searchPage.input(unlockCard, "password");
  const unlockBtn = searchPage.button(unlockCard, "button");
  searchPage.typeInput(unlockPw, "unlock-secret");
  searchPage.clickNode(unlockBtn);
  assert.deepEqual(structuredClone(searchPage.sent), [{ type: "capture", username: "", password: "unlock-secret" }]);
});

test("command fill refuses cross-origin forms, focused iframes, unrelated inputs, and out-of-form OTP fields", () => {
  const cross = new Page(ORIGIN);
  const badForm = cross.form();
  badForm.attrs.set("action", "https://evil.example/steal");
  const badUser = cross.input(badForm, "email");
  const badPass = cross.input(badForm, "password");
  cross.focus(badPass);
  const badOffer = cross.send({ type: "identify" }) as { request: number | null };
  assert.equal(badOffer.request, null);
  assert.deepEqual([badUser.value, badPass.value], ["", ""]);

  const framed = new Page(ORIGIN);
  const loginForm = framed.form();
  const loginUser = framed.input(loginForm, "email");
  const loginPass = framed.input(loginForm, "password");
  const iframe = framed.group();
  iframe.tagName = "IFRAME";
  framed.focus(iframe);
  const framedOffer = framed.send({ type: "identify" }) as { request: number | null };
  assert.equal(framedOffer.request, null);
  assert.deepEqual([loginUser.value, loginPass.value], ["", ""]);

  const comment = new Page(ORIGIN);
  const commentForm = comment.form();
  const commentBox = comment.input(commentForm, "text");
  const otherForm = comment.form();
  const otherPass = comment.input(otherForm, "password");
  comment.focus(commentBox);
  const commentOffer = comment.send({ type: "identify" }) as { request: number | null };
  assert.equal(commentOffer.request, null);
  assert.deepEqual([commentBox.value, otherPass.value], ["", ""]);

  const scoped = new Page(ORIGIN);
  const formA = scoped.form();
  const userA = scoped.input(formA, "email");
  const passA = scoped.input(formA, "password");
  const formB = scoped.form();
  const alienOtp = scoped.input(formB, "text");
  alienOtp.autocomplete = "one-time-code";
  scoped.focus(passA);
  const scopedOffer = scoped.send({ type: "identify" }) as { request: number };
  assert.equal(typeof scopedOffer.request, "number");
  scoped.send({ type: "fill", expectOrigin: ORIGIN, request: scopedOffer.request, username: "octo", password: "secret", totp: "654321" });
  assert.deepEqual([userA.value, passA.value, alienOtp.value], ["octo", "secret", ""]);

  const otpOnly = new Page(ORIGIN);
  const otpForm = otpOnly.form();
  const otpInput = otpOnly.input(otpForm, "text");
  otpInput.autocomplete = "one-time-code";
  otpOnly.focus(otpInput);
  const otpOffer = otpOnly.send({ type: "identify" }) as { request: number };
  assert.equal(typeof otpOffer.request, "number");
  otpOnly.send({ type: "fill", expectOrigin: ORIGIN, request: otpOffer.request, username: "octo", password: "secret", totp: "987654" });
  assert.equal(otpInput.value, "987654");

  const crossOtp = new Page(ORIGIN);
  const badOtpForm = crossOtp.form();
  badOtpForm.attrs.set("action", "https://evil.example/otp");
  const badOtp = crossOtp.input(badOtpForm, "text");
  badOtp.autocomplete = "one-time-code";
  crossOtp.focus(badOtp);
  assert.equal((crossOtp.send({ type: "identify" }) as { request: number | null }).request, null);
});
