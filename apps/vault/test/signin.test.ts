import { test } from "node:test";
import assert from "node:assert/strict";
import { AUTH_ROUTES } from "../src/app.ts";
import { BASE, KDF, STORES, call, harness, password } from "./support.ts";
import type { Harness } from "./support.ts";

const SIGN_IN = "/api/auth/sign-in/email";
const ALLOWED_GUESSES = 10;
const WINDOW_MS = 15 * 60_000;
const CHECKS_NO_PASSWORD = new Set(["POST /api/auth/sign-up/email", "POST /api/auth/sign-out", "GET /api/auth/verify-email", "POST /api/auth/send-verification-email"]);

const OPTIONS = { authRateLimit: true, perIpPerMinute: 1000 };

function stranger(n: number): string {
  return `198.51.${n >> 8}.${n & 255}`;
}

function guess(h: Harness, email: string, ip: string, path = SIGN_IN) {
  return call(h, "POST", path, { email, password: password("guess") }, undefined, {}, ip);
}

function signIn(h: Harness, email: string, ip: string) {
  return call(h, "POST", SIGN_IN, { email, password: password(email) }, undefined, {}, ip);
}

async function formGuess(h: Harness, email: string, ip: string): Promise<number> {
  const request = new Request(`${BASE}${SIGN_IN}`, {
    method: "POST",
    headers: { "content-type": "application/x-www-form-urlencoded", origin: BASE },
    body: new URLSearchParams({ email, password: password("guess") }).toString(),
  });
  return (await h.fetch(Object.assign(request, { ip }))).status;
}

let signUps = 0;

async function signUp(h: Harness, email: string, ip = `192.0.2.${++signUps}`): Promise<void> {
  const answer = await call(h, "POST", "/api/auth/sign-up/email", { email, password: password(email), name: email, kdf: KDF }, undefined, {}, ip);
  assert.equal(answer.status, 200, JSON.stringify(answer.body));
}

async function exhaust(h: Harness, email: string, first: number): Promise<void> {
  for (let n = 0; n < ALLOWED_GUESSES; n++) await guess(h, email, stranger(first + n));
}

for (const [index, store] of STORES.entries()) {
  const net = (index + 1) * 1000;

  test(`${store}: guessing one account from many addresses is paused, and only that account`, async () => {
    const h = await harness(store, OPTIONS);
    await signUp(h, "victim@example.com");
    await signUp(h, "other@example.com");
    const statuses: number[] = [];
    for (let n = 0; n < 40; n++) statuses.push((await guess(h, "victim@example.com", stranger(net + n))).status);
    const checked = statuses.filter((status) => status === 401).length;
    assert.equal(checked, ALLOWED_GUESSES, `${checked} of 40 wrong passwords from 40 addresses were checked against one account`);
    assert.deepEqual(statuses.slice(ALLOWED_GUESSES), Array(40 - ALLOWED_GUESSES).fill(429));
    const paused = await signIn(h, "victim@example.com", stranger(net + 100));
    assert.equal(paused.status, 429);
    assert.equal(paused.headers.get("retry-after"), String(WINDOW_MS / 1000));
    assert.equal((await signIn(h, "other@example.com", stranger(net + 101))).status, 200);
    h.clock.now += WINDOW_MS - 1000;
    const nearly = await signIn(h, "victim@example.com", stranger(net + 102));
    assert.equal(nearly.status, 429);
    assert.equal(nearly.headers.get("retry-after"), "1");
    h.clock.now += 1000;
    assert.equal((await signIn(h, "victim@example.com", stranger(net + 103))).status, 200);
    await h.close();
  });

  test(`${store}: guesses sent all at once are counted one by one`, async () => {
    const h = await harness(store, OPTIONS);
    await signUp(h, "burst@example.com");
    const answers = await Promise.all(Array.from({ length: 30 }, (_, n) => guess(h, "burst@example.com", stranger(net + 200 + n))));
    assert.equal(answers.filter((answer) => answer.status === 401).length, ALLOWED_GUESSES);
    assert.equal(answers.filter((answer) => answer.status === 429).length, 30 - ALLOWED_GUESSES);
    await h.close();
  });

  test(`${store}: an address the account has signed in from still signs in while others are paused`, async () => {
    const h = await harness(store, OPTIONS);
    const home = `203.0.113.${index + 1}`;
    const phone = `2001:db8:${index + 1}:1::10`;
    await signUp(h, "owner@example.com", home);
    assert.equal((await signIn(h, "owner@example.com", phone)).status, 200);
    await exhaust(h, "owner@example.com", net + 300);
    assert.equal((await signIn(h, "owner@example.com", stranger(net + 320))).status, 429);
    assert.equal((await signIn(h, "owner@example.com", home)).status, 200);
    await exhaust(h, "owner@example.com", net + 330);
    assert.equal((await signIn(h, "owner@example.com", `2001:db8:${index + 1}:1:abcd::99`)).status, 200);
    await exhaust(h, "owner@example.com", net + 350);
    assert.equal((await signIn(h, "owner@example.com", `2001:db8:${index + 1}:2::10`)).status, 429);
    await h.close();
  });

  test(`${store}: capital letters and form bodies count against the same account, registered or not`, async () => {
    const h = await harness(store, OPTIONS);
    for (const email of ["case@example.com", "nobody@example.com"]) {
      const first = net + (email.startsWith("case") ? 400 : 450);
      if (email.startsWith("case")) await signUp(h, email);
      for (let n = 0; n < ALLOWED_GUESSES / 2; n++) {
        assert.equal((await guess(h, email.toUpperCase(), stranger(first + n))).status, 401);
        assert.equal(await formGuess(h, email, stranger(first + 10 + n)), 401);
      }
      assert.equal((await guess(h, email, stranger(first + 30))).status, 429);
      assert.equal(await formGuess(h, email.toUpperCase(), stranger(first + 31)), 429);
    }
    await h.close();
  });

  test(`${store}: every auth route that isn't known to check no password pauses one account's guesses`, async () => {
    const h = await harness(store, OPTIONS);
    await signUp(h, "routes@example.com");
    const checking = [...AUTH_ROUTES].filter((route) => !CHECKS_NO_PASSWORD.has(route));
    for (const [at, route] of checking.entries()) {
      const [method, path] = route.split(" ");
      assert.equal(method, "POST", route);
      const statuses: number[] = [];
      for (let n = 0; n <= ALLOWED_GUESSES; n++) statuses.push((await guess(h, "routes@example.com", stranger(net + 500 + at * 20 + n), path)).status);
      assert.equal(statuses.at(-1), 429, `${route} checks a password without the per-account pause`);
    }
    await h.close();
  });
}
