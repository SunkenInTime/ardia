import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { Controller, VERIFICATION_SENT, VERIFY_EMAIL } from "../src/controller.ts";
import { EMPTY_DRAFT, PanelState, draftOf, loginFromDraft, submitSignIn } from "../src/editor.ts";
import type { PanelSource } from "../src/editor.ts";
import type { Login } from "../src/items.ts";
import { FakeServer } from "./fakeServer.ts";
import { backend, clock, fromFetch, memoryClipboard, memorySecrets, memoryStorage } from "./helpers.ts";

const PASSWORD = "correct horse battery staple";

async function ready() {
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
  await controller.signUp("panel@example.com", PASSWORD);
  assert.equal(controller.error, null);
  return { controller, server, time };
}

function deferred<T>() {
  let resolve: (value: T) => void = () => {};
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

function passwordOf(state: PanelState): string | undefined {
  return state.draft?.password;
}

function watching(controller: Controller): PanelState {
  const state = new PanelState(controller);
  controller.subscribe(() => state.observe());
  return state;
}

test("locking clears the editor draft, search, selection and typed secrets", async () => {
  const { controller } = await ready();
  const state = watching(controller);
  const saved = await controller.save("login", { title: "GitHub", username: "octo", password: "gh-pass", urls: ["https://github.com"] });
  state.setQuery("git");
  state.setSelected(saved!.id);
  state.open(draftOf(saved!)!);
  state.edit({ ...state.draft!, password: "half-typed-secret" });
  state.setSecret("typed master password");
  controller.error = "the server answered 500";
  controller.lock();
  assert.equal(state.draft, null);
  assert.equal(state.query, "");
  assert.equal(state.selected, null);
  assert.equal(state.secret, "");
  assert.equal(controller.view().error, null);
});

test("signing in to another account clears the previous account's editor", async () => {
  const { controller } = await ready();
  const state = watching(controller);
  state.open({ ...EMPTY_DRAFT, password: "draft-secret" });
  await controller.signOut();
  assert.equal(state.draft, null);
});

test("a Generate that finishes after lock or after the editor closed never writes a password back", async () => {
  const { controller } = await ready();
  const pending = [deferred<string>(), deferred<string>(), deferred<string>()];
  let calls = 0;
  const source: PanelSource = {
    get epoch() {
      return controller.epoch;
    },
    generate: () => pending[calls++].promise,
    item: (id) => controller.item(id),
    save: (kind, data, id) => controller.save(kind, data, id),
  };
  const state = new PanelState(source);
  controller.subscribe(() => state.observe());
  state.open({ ...EMPTY_DRAFT, title: "New" });
  const afterLock = state.generate();
  controller.lock();
  pending[0].resolve("late-after-lock");
  assert.equal(await afterLock, false);
  assert.equal(state.draft, null);
  await controller.unlock(PASSWORD);
  state.open({ ...EMPTY_DRAFT, title: "Again" });
  const afterClose = state.generate();
  state.close();
  state.open({ ...EMPTY_DRAFT, title: "Fresh" });
  pending[1].resolve("late-after-close");
  assert.equal(await afterClose, false);
  assert.equal(passwordOf(state), "");
  const current = state.generate();
  pending[2].resolve("fresh-password");
  assert.equal(await current, true);
  assert.equal(passwordOf(state), "fresh-password");
});

test("editing only the title keeps every field the compact editor doesn't show", async () => {
  const { controller } = await ready();
  const saved = await controller.save("login", {
    title: "Bank",
    username: "me",
    password: "bank-pass",
    urls: ["https://bank.example", "https://login.bank.example", "https://m.bank.example"],
    match: "site",
    notes: "security questions: blue",
    totp: "JBSWY3DPEHPK3PXP",
    lastUsedAt: 1234,
  });
  const state = new PanelState(controller);
  state.open(draftOf(saved!)!);
  state.edit({ ...state.draft!, title: "My Bank" });
  const edited = await state.save();
  assert.ok(edited);
  assert.equal(state.draft, null);
  const login = controller.item(saved!.id)?.data as Login;
  assert.equal(login.title, "My Bank");
  assert.deepEqual(login.urls, ["https://bank.example", "https://login.bank.example", "https://m.bank.example"]);
  assert.equal(login.match, "site");
  assert.equal(login.notes, "security questions: blue");
  assert.equal(login.totp, "JBSWY3DPEHPK3PXP");
  assert.equal(login.lastUsedAt, 1234);
  assert.equal(login.password, "bank-pass");
});

test("changing or clearing the first address keeps the other addresses", () => {
  const existing: Login = { title: "Bank", username: "me", password: "p", urls: ["https://a.example", "https://b.example"], notes: "n", updatedAt: 1 };
  const draft = { id: "x", title: "Bank", username: "me", password: "p", url: "https://c.example", totp: "" };
  assert.deepEqual(loginFromDraft(draft, existing).urls, ["https://c.example", "https://b.example"]);
  assert.deepEqual(loginFromDraft({ ...draft, url: "" }, existing).urls, ["https://b.example"]);
  assert.equal(loginFromDraft({ ...draft, url: "" }, existing).notes, "n");
  assert.deepEqual(loginFromDraft({ ...draft, url: "https://new.example" }, null).urls, ["https://new.example"]);
});
const ROOT = fileURLToPath(new URL("..", import.meta.url));

function sources(): [string, string][] {
  return ["src", "test"].flatMap((dir) =>
    readdirSync(`${ROOT}${dir}`)
      .filter((name) => /\.tsx?$/.test(name))
      .map((name): [string, string] => [`${dir}/${name}`, readFileSync(`${ROOT}${dir}/${name}`, "utf8")]),
  );
}

test("signing in after verifying the email works on the first click, even with the old error still showing", async () => {
  const server = new FakeServer();
  const controller = new Controller({ http: fromFetch(server.fetch), backend, secrets: memorySecrets(), storage: memoryStorage(), clipboard: memoryClipboard(), activeUrl: () => null, now: clock().now });
  await controller.start();
  const form = { server: "https://vault.test", email: "late@example.com" };
  server.unverified.add("late@example.com");
  await submitSignIn(controller, form, PASSWORD, true);
  assert.equal(controller.error, VERIFY_EMAIL);
  await controller.resendVerification(form.email);
  assert.deepEqual(server.resent, ["late@example.com"]);
  assert.equal(controller.view().notice, VERIFICATION_SENT);
  controller.error = VERIFY_EMAIL;
  server.unverified.delete("late@example.com");
  await submitSignIn(controller, form, PASSWORD, false);
  assert.equal(controller.error, null);
  assert.equal(controller.phase, "unlocked");
});

test("a server that can't be saved stops the sign-in before it starts", async () => {
  const server = new FakeServer();
  const controller = new Controller({ http: fromFetch(server.fetch), backend, secrets: memorySecrets(), storage: memoryStorage(), clipboard: memoryClipboard(), activeUrl: () => null, now: clock().now });
  await controller.start();
  let signIns = 0;
  const source = { view: () => controller.view(), configure: (server: string) => controller.configure(server), signUp: async () => void signIns++, signIn: async () => void signIns++ };
  await submitSignIn(source, { server: "http://plain.example", email: "x@example.com" }, PASSWORD, false);
  assert.equal(signIns, 0);
  assert.match(controller.error ?? "", /https/);
});

test("plugin code infers host types instead of casting them", () => {
  const scanned = sources().filter(([path]) => path !== "test/editor.test.ts");
  assert.ok(scanned.some(([path]) => path === "src/panel.tsx"));
  for (const [path, text] of scanned) {
    assert.doesNotMatch(text, /as unknown as|as never\b/, path);
    assert.doesNotMatch(text, /type Tab = \{|as Tab\b/, path);
  }
});
