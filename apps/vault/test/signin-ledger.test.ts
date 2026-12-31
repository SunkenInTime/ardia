import { test } from "node:test";
import assert from "node:assert/strict";
import { signInWaitSeconds } from "../src/repository.ts";
import { KDF, STORES, call, harness, password } from "./support.ts";

const ALLOWED_GUESSES = 10;
const WINDOW_MS = 15 * 60_000;

for (const [index, store] of STORES.entries()) {
  test(`${store}: in every reachable state of the account counter at most ten guesses fit in a window`, async () => {
    const h = await harness(store);
    const step = WINDOW_MS / 3;
    type Event = "guess" | "succeed" | "wait";
    const seen = new Set<string>(["0:0"]);
    const paths: Event[][] = [[]];
    let replays = 0;
    for (const path of paths) {
      for (const event of ["guess", "succeed", "wait"] as const) {
        const account = `account-${replays++}`;
        const start = h.clock.now + replays * WINDOW_MS * 10;
        let now = start;
        let model = { attempts: 0, age: 0, checked: 0 };
        for (const taken of [...path, event]) {
          if (taken === "wait") {
            now += step;
            if (model.attempts) model.age++;
          } else if (taken === "succeed") {
            await h.repo.rememberSignIn("nobody", account, null, now);
            model = { attempts: 0, age: 0, checked: 0 };
          } else {
            if (!model.attempts || model.age >= 3) model = { attempts: 0, age: 0, checked: 0 };
            model.attempts++;
          const count = await h.repo.countSignIn(account, now);
          assert.deepEqual(count, { attempts: model.attempts, windowStartedAt: now - model.age * step }, [...path, event].join(" "));
          if (signInWaitSeconds(count, now) === 0) model.checked++;
          assert.equal(model.checked, Math.min(model.attempts, ALLOWED_GUESSES));
          }
        }
        const state = `${Math.min(model.attempts, ALLOWED_GUESSES + 1)}:${Math.min(model.age, 3)}`;
        if (!seen.has(state)) {
          seen.add(state);
          paths.push([...path, event]);
        }
      }
    }
    assert.equal(seen.size, 1 + (ALLOWED_GUESSES + 1) * 4);
    await h.close();
  });

  test(`${store}: an account keeps only its twenty newest addresses`, async () => {
    const h = await harness(store);
    const email = "traveller@example.com";
    const first = `192.0.2.${200 + index}`;
    const signedUp = await call(h, "POST", "/api/auth/sign-up/email", { email, password: password(email), name: email, kdf: KDF }, undefined, {}, first);
    assert.equal(signedUp.status, 200, JSON.stringify(signedUp.body));
    const user = await call(h, "POST", "/api/auth/sign-in/email", { email, password: password(email) }, undefined, {}, first);
    for (let n = 1; n <= 20; n++) await h.repo.rememberSignIn(user.body.user.id, "traveller", `203.0.113.${n}`, h.clock.now + n);
    assert.equal(await h.repo.knowsAddress(email, first), false);
    assert.equal(await h.repo.knowsAddress(email, "203.0.113.1"), true);
    assert.equal(await h.repo.knowsAddress(email, "203.0.113.20"), true);
    await h.close();
  });

  test(`${store}: a sign-in recorded late doesn't move an address back to an older time`, async () => {
    const h = await harness(store);
    const email = "overlap@example.com";
    const signedUp = await call(h, "POST", "/api/auth/sign-up/email", { email, password: password(email), name: email, kdf: KDF }, undefined, {}, `192.0.2.${220 + index}`);
    assert.equal(signedUp.status, 200, JSON.stringify(signedUp.body));
    const id = signedUp.body.user.id;
    const remember = (address: string, after: number) => h.repo.rememberSignIn(id, "overlap", address, h.clock.now + after);
    await remember("203.0.113.100", 100);
    await remember("203.0.113.100", 1);
    for (let n = 2; n <= 21; n++) await remember(`203.0.113.${n}`, n);
    assert.equal(await h.repo.knowsAddress(email, "203.0.113.100"), true);
    assert.equal(await h.repo.knowsAddress(email, "203.0.113.2"), false);
    await h.close();
  });
}
