import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import vm from "node:vm";

const SCRIPT = readFileSync(new URL("../assets/webkit/notify_page.js", import.meta.url), "utf8");
const SITE = "https://site.example";

function page() {
  class PermissionStatus extends EventTarget {
    #name;
    constructor(name) {
      super();
      this.#name = name;
    }
    get name() {
      return this.#name;
    }
    get state() {
      return "prompt";
    }
  }
  class Permissions {
    query(descriptor) {
      const name = descriptor?.name;
      if (typeof name !== "string") return Promise.reject(new TypeError("no name"));
      return Promise.resolve(new PermissionStatus(name));
    }
  }
  const document = new EventTarget();
  const navigator = { permissions: new Permissions() };
  const context = vm.createContext({ document, navigator, Permissions, PermissionStatus, EventTarget, Event, CustomEvent, URL, queueMicrotask, location: { href: "https://site.example/", origin: SITE } });
  context.window = context;
  vm.runInContext(SCRIPT, context);
  const reply = (detail) => document.dispatchEvent(new CustomEvent("ardia:notification-reply", { detail: JSON.stringify(detail) }));
  return { reply, query: (descriptor) => navigator.permissions.query(descriptor), permission: () => context.Notification.permission, context };
}

test("both ways to read the notification permission agree, before and after a change", async () => {
  const { reply, query, permission } = page();
  const early = await query({ name: "notifications" });
  for (const [value, state] of [["default", "prompt"], ["denied", "denied"], ["granted", "granted"], ["default", "prompt"]]) {
    reply({ type: "permission", origin: SITE, value });
    assert.equal(permission(), value);
    assert.equal(early.state, state);
    assert.equal((await query({ name: "notifications" })).state, state);
  }
});

test("a page that watches the permission hears each change once", async () => {
  const { reply, query } = page();
  const status = await query({ name: "notifications" });
  const heard = [];
  status.addEventListener("change", () => heard.push(status.state));
  for (const value of ["default", "denied", "denied", "granted"]) reply({ type: "permission", origin: SITE, value });
  assert.deepEqual(heard, ["denied", "granted"]);
});

test("the answer to the page's own request reaches both", async () => {
  const { reply, query, permission, context } = page();
  const asked = new Promise((resolve) => context.document.addEventListener("ardia:notification", (event) => resolve(JSON.parse(event.detail).id)));
  const answered = context.Notification.requestPermission();
  reply({ type: "answer", id: await asked, value: "denied" });
  assert.equal(await answered, "denied");
  assert.equal(permission(), "denied");
  assert.equal((await query({ name: "notifications" })).state, "denied");
});

test("other permissions and bad questions stay WebKit's own", async () => {
  const { reply, query } = page();
  reply({ type: "permission", origin: SITE, value: "granted" });
  assert.equal((await query({ name: "geolocation" })).state, "prompt");
  await assert.rejects(query(), TypeError);
  await assert.rejects(query({}), TypeError);
});

test("an answer meant for another site changes nothing", async () => {
  const { reply, query, permission } = page();
  const status = await query({ name: "notifications" });
  let heard = 0;
  status.addEventListener("change", () => heard++);
  reply({ type: "permission", origin: "https://other.example", value: "granted" });
  reply({ type: "permission", value: "granted" });
  assert.equal(permission(), "default");
  assert.equal(status.state, "prompt");
  assert.equal(heard, 0);
});

test("a status the page still holds hears the change after many newer questions", async () => {
  const { reply, query } = page();
  const first = await query({ name: "notifications" });
  let heard = 0;
  first.addEventListener("change", () => heard++);
  const newer = [];
  for (let n = 0; n < 150; n++) newer.push(await query({ name: "notifications" }));
  reply({ type: "permission", origin: SITE, value: "granted" });
  assert.equal(heard, 1);
  assert.equal(newer.length, 150);
});

test("the permission WebKit was asked for decides, not a name that changes when read again", async () => {
  const { reply, query } = page();
  reply({ type: "permission", origin: SITE, value: "granted" });
  for (const [names, state] of [[["geolocation", "notifications"], "prompt"], [["notifications", "geolocation"], "granted"]]) {
    let reads = 0;
    const status = await query({
      get name() {
        return names[Math.min(reads++, 1)];
      },
    });
    assert.equal(reads, 1);
    assert.equal(status.state, state);
  }
});

test("a change made while the last one is still being told is told once to every status", async () => {
  const { reply, query } = page();
  const first = await query({ name: "notifications" });
  const second = await query({ name: "notifications" });
  const heard = [];
  let nested = false;
  first.addEventListener("change", () => {
    heard.push(`first ${first.state}`);
    if (nested) return;
    nested = true;
    for (const value of ["denied", "granted"]) reply({ type: "permission", origin: SITE, value });
  });
  second.addEventListener("change", () => heard.push(`second ${second.state}`));
  reply({ type: "permission", origin: SITE, value: "granted" });
  assert.deepEqual(heard, ["first granted", "first denied", "second denied", "first granted", "second granted"]);
});
