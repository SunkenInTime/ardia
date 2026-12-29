import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { runInNewContext } from "node:vm";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
const source = read("../assets/webkit/page_media.js").replace(/^\s*ARDIA_[A-Z_]+;?$/gm, "");
const rust = read("../src/telemetry.rs");
const listed = [.../KEY_STATUSES_ONLY_IN_DIAGNOSTICS: \[&str; \d+\] = \[([^\]]*)\]/.exec(rust)[1].matchAll(/"([^"]+)"/g)].map((name) => name[1]);

const setup = `
  class EventTarget {
    addEventListener(type, run) { ((this.heard ??= {})[type] ??= []).push(run); }
    dispatchEvent(event) { for (const run of this.heard?.[event.type] ?? []) run(event); return true; }
  }
  class Event { constructor(type) { this.type = type; } preventDefault() {} get target() { return null; } }
  class CustomEvent extends Event { constructor(type, init) { super(type); this.held = init?.detail; } get detail() { return this.held; } }
  class MouseEvent extends Event {}
  class Node extends EventTarget { get isConnected() { return true; } }
  class HTMLMediaElement extends Node { play() {} get error() { return null; } }
  class MediaError { get code() { return 0; } }
  class DOMException extends Error {}
  class Navigator {}
  class MediaKeyStatusMap { constructor(entries) { this.entries = entries; } forEach(run) { for (const [id, status] of this.entries) run(status, id, this); } }
  class MediaKeySession extends EventTarget { get keyStatuses() { return new MediaKeyStatusMap(this.now ?? []); } }
  class MediaKeys { createSession(type) { if (type === "bad") throw new TypeError("bad type"); const made = new MediaKeySession(); made.type = type; return made; } }
  const window = globalThis;
  Object.assign(globalThis, { window, MediaKeyStatusMap, MediaKeySession, MediaKeys });
  const navigator = {};
  const document = new Node();
  const told = [];
  document.addEventListener("ardia:media-fault", (e) => told.push(e.detail));
`;

function page(hostname, protocol = "https:") {
  const context = { location: { hostname, protocol } };
  return runInNewContext(`${setup}\n${source}\n;({ told, keys: () => new MediaKeys(), MediaKeys, MediaKeyStatusMap, MediaKeySession, Event, builtIns: { Object, Reflect, EventTarget, CustomEvent, Array, Function } })`, context);
}

const change = ({ Event }, session, now) => {
  session.now = now;
  session.dispatchEvent(new Event("keystatuseschange"));
};
const plain = (told) => [...told];

test("a blocked picture is told once per session, by a fixed name and without its key", () => {
  const at = page("www.primevideo.com");
  const session = at.keys().createSession("temporary");
  assert.equal(session.type, "temporary", "the page's own arguments go through");
  change(at, session, [["key-1", "status-pending"]]);
  assert.deepEqual(plain(at.told), []);
  change(at, session, [["key-1", "usable"], ["key-2", "output-restricted"]]);
  change(at, session, [["key-1", "output-restricted"], ["key-2", "output-restricted"]]);
  assert.deepEqual(plain(at.told), ["key_status_usable", "key_status_output_restricted"]);
  change(at, at.keys().createSession(), [["key-3", "output-restricted"]]);
  assert.deepEqual(plain(at.told), ["key_status_usable", "key_status_output_restricted", "key_status_output_restricted"]);
});

test("every status the app lists has one name on the page, and nothing else gets through", () => {
  const at = page("disneyplus.com");
  for (const status of ["usable", "expired", "output-restricted", "output-downscaled", "internal-error", "status-pending", "released", "https://a.test/?key=1", ""]) {
    change(at, at.keys().createSession(), [["key", status]]);
  }
  assert.deepEqual(plain(at.told), listed);
});

test("other sites and plain http keep their own createSession", () => {
  for (const at of [page("example.com"), page("primevideo.com.example"), page("www.primevideo.com", "http:")]) {
    change(at, at.keys().createSession(), [["key", "output-restricted"]]);
    assert.deepEqual(plain(at.told), []);
  }
});

test("the page sees its own errors, and changing the built-ins later can't stop or read the report", () => {
  const at = page("primevideo.com");
  assert.throws(() => at.keys().createSession("bad"), /bad type/);
  const { Object: PageObject, Reflect: PageReflect, EventTarget, Function: PageFunction } = at.builtIns;
  const broken = () => { throw new Error("the page's own"); };
  for (const [owner, name] of [[PageObject, "create"], [PageReflect, "apply"], [EventTarget.prototype, "addEventListener"], [PageFunction.prototype, "apply"], [PageFunction.prototype, "call"]]) owner[name] = broken;
  const session = at.keys().createSession();
  at.MediaKeyStatusMap.prototype.forEach = () => { throw new Error("the page's own"); };
  Object.defineProperty(at.MediaKeySession.prototype, "keyStatuses", { get() { return new at.MediaKeyStatusMap([["key", "usable"]]); } });
  change(at, session, [["key", "output-restricted"]]);
  assert.deepEqual(plain(at.told), ["key_status_output_restricted"]);
});
