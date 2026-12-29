import { BrowseError, CdpError, ConnectionLost, Gated } from "../daemon-errors.ts";
import type { State } from "../state/state.ts";
import type { Browser, CdpResult } from "./browser.ts";
import { Cancelled, currentSignal, later } from "./cancel.ts";
import { timerMs } from "./link.ts";

export const BROWSER = "browser";
export const SESSION_GONE = ["Session with given id not found", "No session with given id", "no attached session has that sessionId"];
export const SESSION_NOT_FOUND_CODE = -32001;
export const ATTACH_TIMEOUT = 10;
export const RESET_NOTICES: Readonly<Record<string, string>> = {
  reopened:
    "→ This session's DevTools connection was reopened since the last cdp call (it closes after 30 s idle), " +
    "so cdp got a fresh session there: domains and settings earlier cdp calls turned on are off again",
  replaced:
    "→ The DevTools session earlier cdp calls used there was gone (the tab or Ardia dropped it), so cdp attached a new one " +
    "on the same DevTools connection: domains and settings earlier cdp calls turned on are off again",
};

export type RawStatus = "kept" | "shared" | "attached" | "reattached";

export const EVENT_LIMIT = 1000;
export const EVENT_CHARS = 8 * 1024 * 1024;
export const EVENT_PARAMS_CHARS = 1024 * 1024;
export const TOTAL_CHARS = 32 * 1024 * 1024;
export const READ_LIMIT = 100;
export const DETACH_TIMEOUT = 5;
export const PATTERN_CHARS = 256;
const EVENT_PATTERN = /^[A-Za-z0-9_.*-]+(,[A-Za-z0-9_.*-]+)*$/u;

export type RawEvent = { seq: number; method: string; sessionId: string | null; text: string };
export type ChildSession = { sessionId: string; parent: string | null; targetId: string | null; type: string | null; url: string | null };
export type EventQuery = { sessionId?: string | null; match?: string | null; limit?: number | null; clear?: boolean; since?: number | null };
export type WaitOptions = { sessionId?: string | null; timeout?: number | null; since?: number | null; signal?: AbortSignal | null };

type Waiter = { sessionId: string | null; matches: (event: RawEvent) => boolean; resolve: (event: RawEvent) => void; reject: (error: Error) => void };

class EventLog {
  events: RawEvent[] = [];
  chars = 0;
  dropped = 0;
  seq = 0;
  readonly waiters = new Set<Waiter>();
}

class RawSessions {
  browser: Browser | null = null;
  sessions = new Map<string, string | null>();
  reset = new Map<string, string>();
  readonly logs = new Map<string, EventLog>();
  owners = new Map<string, string>();
  children = new Map<string, Map<string, ChildSession>>();
  readonly ended = new Set<string>();
  readonly undetached = new Map<string, Set<string>>();
  chars = 0;
  watchedLink: unknown = null;
}

const RAW = new WeakMap<State, RawSessions>();
const WATCHED = new WeakSet<State>();

function of(state: State): RawSessions {
  let raw = RAW.get(state);
  if (raw === undefined) {
    raw = new RawSessions();
    RAW.set(state, raw);
  }
  if (!WATCHED.has(state)) {
    WATCHED.add(state);
    state.listeners.push((page, method, params, session) => {
      if (page !== null) return;
      const sessionId = typeof session === "string" && session ? session : null;
      if (method === "Target.detachedFromTarget") noteEnded(raw, text(params["sessionId"]));
      if (method === "Target.targetDestroyed") forgetTarget(state, typeof params["targetId"] === "string" ? params["targetId"] : null);
      if (sessionId === null) {
        if (method === "Target.detachedFromTarget") forgetDetached(state, raw, text(params["sessionId"]));
        if (raw.browser === state.browser && raw.sessions.has(BROWSER) && raw.sessions.get(BROWSER) === null) record(raw, BROWSER, null, method, params);
        return;
      }
      const key = raw.owners.get(sessionId);
      if (key === undefined) return;
      if (method === "Target.attachedToTarget") adoptChild(raw, key, sessionId, params);
      else if (method === "Target.detachedFromTarget") dropChild(raw, key, typeof params["sessionId"] === "string" ? params["sessionId"] : null);
      record(raw, key, sessionId, method, params);
    });
  }
  return raw;
}

function logOf(raw: RawSessions, key: string): EventLog {
  let log = raw.logs.get(key);
  if (log === undefined) {
    log = new EventLog();
    raw.logs.set(key, log);
  }
  return log;
}

function encoded(params: unknown): string {
  let given: string | undefined;
  try {
    given = JSON.stringify(params);
  } catch {
    given = undefined;
  }
  if (given === undefined) return '{"unreadable":true}';
  if (given.length > EVENT_PARAMS_CHARS) return JSON.stringify({ truncated: true, chars: given.length });
  return given;
}

function dropOldest(raw: RawSessions, log: EventLog): void {
  const old = log.events.shift() as RawEvent;
  log.chars -= old.text.length;
  raw.chars -= old.text.length;
  log.dropped += 1;
}

function record(raw: RawSessions, key: string, sessionId: string | null, method: string, params: unknown): void {
  const log = logOf(raw, key);
  log.seq += 1;
  const event: RawEvent = { seq: log.seq, method, sessionId, text: encoded(params) };
  log.events.push(event);
  log.chars += event.text.length;
  raw.chars += event.text.length;
  while (log.events.length > EVENT_LIMIT || (log.chars > EVENT_CHARS && log.events.length > 1)) dropOldest(raw, log);
  while (raw.chars > TOTAL_CHARS) {
    let largest: EventLog | null = null;
    for (const other of raw.logs.values()) if (other.events.length > 0 && (largest === null || other.chars > largest.chars)) largest = other;
    if (largest === null || (largest === log && log.events.length <= 1)) break;
    dropOldest(raw, largest);
  }
  for (const waiter of [...log.waiters]) {
    if (!waiter.matches(event)) continue;
    log.waiters.delete(waiter);
    waiter.resolve(event);
  }
}

function text(value: unknown): string | null {
  return typeof value === "string" && value ? value : null;
}

const ENDED_KEPT = 512;

function noteEnded(raw: RawSessions, sessionId: string | null): void {
  if (sessionId === null) return;
  raw.ended.add(sessionId);
  for (const oldest of raw.ended) {
    if (raw.ended.size <= ENDED_KEPT) break;
    raw.ended.delete(oldest);
  }
}

function adoptChild(raw: RawSessions, key: string, parent: string | null, params: Record<string, unknown>): void {
  const child = text(params["sessionId"]);
  if (child === null || raw.owners.has(child) || raw.ended.has(child)) return;
  const info = params["targetInfo"] !== null && typeof params["targetInfo"] === "object" ? (params["targetInfo"] as Record<string, unknown>) : {};
  raw.owners.set(child, key);
  let held = raw.children.get(key);
  if (held === undefined) {
    held = new Map();
    raw.children.set(key, held);
  }
  held.set(child, { sessionId: child, parent, targetId: text(info["targetId"]), type: text(info["type"]), url: text(info["url"]) });
}

function dropChild(raw: RawSessions, key: string, child: string | null): void {
  if (child === null) return;
  const held = raw.children.get(key);
  if (held === undefined || !held.has(child)) return;
  const gone = new Set([child]);
  for (let grew = true; grew; ) {
    grew = false;
    for (const [sessionId, info] of held) {
      if (gone.has(sessionId) || info.parent === null || !gone.has(info.parent)) continue;
      gone.add(sessionId);
      grew = true;
    }
  }
  for (const sessionId of gone) {
    held.delete(sessionId);
    raw.owners.delete(sessionId);
  }
  const log = raw.logs.get(key);
  for (const waiter of [...(log?.waiters ?? [])]) {
    if (waiter.sessionId === null || !gone.has(waiter.sessionId)) continue;
    log?.waiters.delete(waiter);
    waiter.reject(childDetached(waiter.sessionId));
  }
}

function childDetached(sessionId: string): BrowseError {
  return new BrowseError(
    `The child DevTools session ${sessionId} cdp wait was listening on was detached; attach it again ` +
      "(Target.attachToTarget with flatten:true, or Target.setAutoAttach) and use the new sessionId `cdp session` lists",
    null,
    "cdp_detached",
  );
}

function forgetDetached(state: State, raw: RawSessions, sessionId: string | null): void {
  if (sessionId === null) return;
  forgetSession(state, sessionId);
  const owner = raw.owners.get(sessionId);
  if (owner !== undefined && raw.sessions.get(owner) !== sessionId) dropChild(raw, owner, sessionId);
}

const ATTACH_METHODS: ReadonlySet<string> = new Set(["Target.attachToTarget", "Target.attachToBrowserTarget"]);

export function adoptAttached(state: State, key: string, parent: string | null, method: string, params: unknown, result: CdpResult): void {
  if (!ATTACH_METHODS.has(method)) return;
  const given = params !== null && typeof params === "object" ? (params as Record<string, unknown>) : {};
  if (method === "Target.attachToTarget" && given["flatten"] !== true) return;
  const raw = RAW.get(state);
  const child = text(result["sessionId"]);
  if (raw === undefined || raw.browser !== state.browser || child === null || !raw.sessions.has(key)) return;
  if (parent !== null && raw.owners.get(parent) !== key) return;
  const targetId = method === "Target.attachToTarget" ? text(given["targetId"]) : null;
  const info = targetId === null ? undefined : state.targetInfos.get(targetId);
  const type = method === "Target.attachToBrowserTarget" ? "browser" : text(info?.["type"]);
  adoptChild(raw, key, parent, { sessionId: child, targetInfo: { targetId, type, url: text(info?.["url"]) } });
}

function dropOwned(raw: RawSessions, key: string): void {
  for (const [sessionId, owner] of [...raw.owners]) if (owner === key) raw.owners.delete(sessionId);
  raw.children.delete(key);
}

function failWaiters(raw: RawSessions, key: string, error: Error): void {
  const log = raw.logs.get(key);
  if (log === undefined) return;
  const waiters = [...log.waiters];
  log.waiters.clear();
  for (const waiter of waiters) waiter.reject(error);
}

function detachedError(key: string): BrowseError {
  const where = key === BROWSER ? "the browser" : "that tab";
  return new BrowseError(`The raw DevTools session on ${where} was detached while cdp wait was waiting; run the cdp call that turns its domain on again`, null, "cdp_detached");
}

export function rawSessionOf(state: State, key: string): string | null {
  return RAW.get(state)?.sessions.get(key) ?? null;
}

export function forgetSession(state: State, sessionId: string | null): void {
  const raw = RAW.get(state);
  if (raw === undefined || !sessionId) return;
  for (const [key, held] of [...raw.sessions]) {
    if (held === sessionId) {
      raw.sessions.delete(key);
      raw.reset.set(key, "replaced");
      dropOwned(raw, key);
      failWaiters(raw, key, detachedError(key));
    }
  }
}

export function forgetTarget(state: State, targetId: string | null): void {
  const raw = RAW.get(state);
  if (raw === undefined || !targetId) return;
  const held = raw.sessions.has(targetId) || raw.logs.has(targetId);
  raw.sessions.delete(targetId);
  raw.reset.delete(targetId);
  if (!held) return;
  dropOwned(raw, targetId);
  failWaiters(raw, targetId, new BrowseError("The tab cdp wait was waiting on closed", null, "tab_gone"));
  raw.chars -= raw.logs.get(targetId)?.chars ?? 0;
  raw.logs.delete(targetId);
}

const ENVELOPE_GONE = ["Session with given id not found", "no attached session has that sessionId"];

export function envelopeGone(error: CdpError): boolean {
  return error.cdpCode === SESSION_NOT_FOUND_CODE || ENVELOPE_GONE.some((gone) => error.cdpMessage.includes(gone));
}

export function sessionGone(error: CdpError): boolean {
  return error.cdpCode === SESSION_NOT_FOUND_CODE || SESSION_GONE.some((gone) => error.cdpMessage.includes(gone));
}

async function attach(state: State, key: string): Promise<string | null> {
  const browser = state.browser as Browser;
  if (key === BROWSER) {
    try {
      const result = await browser.send("Target.attachToBrowserTarget", null, { timeout: ATTACH_TIMEOUT });
      if (!Object.hasOwn(result, "sessionId")) return null;
      return result["sessionId"] as string;
    } catch (error) {
      if (error instanceof Gated || error instanceof CdpError) return null;
      throw error;
    }
  }
  let result: CdpResult;
  try {
    result = await browser.send("Target.attachToTarget", { targetId: key, flatten: true }, { timeout: ATTACH_TIMEOUT });
  } catch (error) {
    if (error instanceof Gated) throw error.during("cdp");
    throw error;
  }
  if (!Object.hasOwn(result, "sessionId")) throw new BrowseError("Ardia didn't give cdp a session on that tab", null, "tab_detached");
  return result["sessionId"] as string;
}

export async function sessionFor(state: State, key: string): Promise<[string | null, RawStatus]> {
  const raw = of(state);
  if (raw.browser !== state.browser) {
    if (raw.browser !== null) {
      const reset = new Map<string, string>();
      for (const held of [...raw.reset.keys(), ...raw.sessions.keys()]) reset.set(held, "reopened");
      raw.reset = reset;
    }
    raw.browser = state.browser;
    raw.sessions = new Map();
    raw.owners = new Map();
    raw.children = new Map();
    raw.undetached.clear();
    for (const held of raw.logs.keys()) failWaiters(raw, held, new ConnectionLost());
  }
  if (raw.sessions.has(key)) {
    const session = raw.sessions.get(key) ?? null;
    return [session, session || key !== BROWSER ? "kept" : "shared"];
  }
  const session = await attach(state, key);
  raw.sessions.set(key, session);
  logOf(raw, key);
  if (!session) return [null, "shared"];
  raw.owners.set(session, key);
  const reason = raw.reset.get(key);
  raw.reset.delete(key);
  if (reason === undefined) return [session, "attached"];
  state.addNotice(RESET_NOTICES[reason] as string);
  return [session, "reattached"];
}

function call(state: State, method: string, params: unknown, session: string | null, timeout: number): Promise<CdpResult> {
  const closing = method === "Target.closeTarget" && params !== null && typeof params === "object" ? (params as Record<string, unknown>)["targetId"] : null;
  const send = () => (state.browser as Browser).send(method, params as CdpResult, { session, timeout, mutation: true });
  return typeof closing === "string" ? state.sendClose(closing, send) : send();
}

export async function send(state: State, key: string, method: string, params: unknown, timeout: number): Promise<[CdpResult, RawStatus]> {
  let [session, status] = await sessionFor(state, key);
  try {
    return [await call(state, method, params, session, timeout), status];
  } catch (error) {
    if (!(error instanceof CdpError) || !session || !sessionGone(error)) throw error;
  }
  forgetSession(state, session);
  [session, status] = await sessionFor(state, key);
  return [await call(state, method, params, session, timeout), status];
}

export function ownerOf(state: State, sessionId: string): string | null {
  const raw = RAW.get(state);
  if (raw === undefined || raw.browser !== state.browser) return null;
  return raw.owners.get(sessionId) ?? null;
}

export async function sendToSession(state: State, sessionId: string, method: string, params: unknown, timeout: number): Promise<CdpResult> {
  const raw = of(state);
  const key = ownerOf(state, sessionId);
  if (key === null) throw unknownSession(sessionId);
  try {
    return await call(state, method, params, sessionId, timeout);
  } catch (error) {
    if (error instanceof CdpError && sessionGone(error)) {
      if (raw.sessions.get(key) === sessionId) forgetSession(state, sessionId);
      else dropChild(raw, key, sessionId);
    }
    throw error;
  }
}

export function unknownSession(sessionId: string): BrowseError {
  return new BrowseError(
    `cdp --cdp-session ${sessionId} isn't a DevTools session cdp attached: give the sessionId of a cdp session or of a child it attached ` +
      "(Target.attachedToTarget after Target.setAutoAttach, or Target.attachToTarget), as `cdp session` lists them",
    null,
    "not_found",
  );
}

function globMatches(parts: readonly string[], method: string): boolean {
  const first = parts[0] as string;
  const last = parts[parts.length - 1] as string;
  if (!method.startsWith(first) || method.length < first.length + last.length || !method.endsWith(last)) return false;
  let at = first.length;
  const stop = method.length - last.length;
  for (const part of parts.slice(1, -1)) {
    const found = method.indexOf(part, at);
    if (found < 0 || found + part.length > stop) return false;
    at = found + part.length;
  }
  return true;
}

export function eventMatcher(pattern: string | null | undefined): (method: string) => boolean {
  if (pattern === null || pattern === undefined || pattern === "" || pattern === "*") return () => true;
  if (pattern.length > PATTERN_CHARS || !EVENT_PATTERN.test(pattern)) {
    throw new BrowseError(`${pattern.slice(0, 80)} isn't an event pattern; give Domain.event, Domain.* or Domain (commas between several)`, null, "usage");
  }
  const tests = pattern.split(",").map((one): ((method: string) => boolean) => {
    if (!one.includes(".") && !one.includes("*")) return (method) => method.startsWith(`${one}.`);
    if (!one.includes("*")) return (method) => method === one;
    const parts = one.split("*");
    return (method) => globMatches(parts, method);
  });
  return (method) => tests.some((check) => check(method));
}

function plain(event: RawEvent): Record<string, unknown> {
  return { seq: event.seq, method: event.method, sessionId: event.sessionId, params: JSON.parse(event.text) as unknown };
}

function knownSession(raw: RawSessions, key: string, log: EventLog | undefined, sessionId: string): boolean {
  return raw.sessions.get(key) === sessionId || raw.owners.get(sessionId) === key || (log?.events.some((event) => event.sessionId === sessionId) ?? false);
}

export function sessionOwner(state: State, sessionId: string): string | null {
  const owner = ownerOf(state, sessionId);
  if (owner !== null) return owner;
  const raw = RAW.get(state);
  if (raw === undefined) return null;
  for (const [key, log] of raw.logs) if (log.events.some((event) => event.sessionId === sessionId)) return key;
  return null;
}

export function readEvents(state: State, key: string, query: EventQuery = {}): Record<string, unknown> {
  const raw = RAW.get(state);
  const matches = eventMatcher(query.match);
  const sessionId = query.sessionId ?? null;
  const since = query.since ?? null;
  const limit = Math.max(1, Math.min(EVENT_LIMIT, query.limit ?? READ_LIMIT));
  const log = raw?.logs.get(key);
  const held = raw !== undefined && raw.browser === state.browser ? (raw.sessions.get(key) ?? null) : null;
  if (sessionId !== null && (raw === undefined || !knownSession(raw, key, log, sessionId))) throw unknownSession(sessionId);
  if (raw === undefined || log === undefined) return { target: key, sessionId: held, events: [], matched: 0, more: 0, dropped: 0, buffered: 0, next: since ?? 0 };
  const wanted = (event: RawEvent) => (sessionId === null || event.sessionId === sessionId) && (since === null || event.seq > since) && matches(event.method);
  const matched = log.events.filter(wanted);
  const picked = since === null ? matched.slice(-limit) : matched.slice(0, limit);
  const more = matched.length - picked.length;
  const next = since !== null && more > 0 ? (picked.at(-1) as RawEvent).seq : Math.max(log.seq, since ?? 0);
  const dropped = log.dropped;
  if (query.clear === true && picked.length > 0) {
    const shown = new Set(picked);
    log.events = log.events.filter((event) => !shown.has(event));
    const kept = log.events.reduce((sum, event) => sum + event.text.length, 0);
    raw.chars -= log.chars - kept;
    log.chars = kept;
  }
  if (query.clear === true && log.events.length === 0) log.dropped = 0;
  return { target: key, sessionId: held, events: picked.map(plain), matched: matched.length, more, dropped, buffered: log.events.length, next };
}

export function waitForEvent(state: State, key: string, pattern: string, options: WaitOptions = {}): Promise<Record<string, unknown>> {
  const matches = eventMatcher(pattern);
  const raw = of(state);
  const sessionId = options.sessionId ?? null;
  const since = options.since ?? null;
  const signal = options.signal === undefined ? currentSignal() : options.signal;
  const wanted = (event: RawEvent) => (sessionId === null || event.sessionId === sessionId) && (since === null || event.seq > since) && matches(event.method);
  const buffered = raw.logs.get(key);
  if (sessionId !== null && !knownSession(raw, key, buffered, sessionId)) return Promise.reject(unknownSession(sessionId));
  if (since !== null) {
    const early = buffered?.events.find(wanted);
    if (early !== undefined) return Promise.resolve(plain(early));
  }
  const held = raw.browser === state.browser && raw.sessions.has(key);
  if (!held) {
    const where = key === BROWSER ? "--target browser" : "that tab";
    return Promise.reject(
      new BrowseError(`cdp wait has no DevTools session on ${where} to listen on: turn the domain on first, like \`ardia browse cdp Page.enable\``, null, "no_data"),
    );
  }
  if (sessionId !== null && raw.sessions.get(key) !== sessionId && raw.owners.get(sessionId) !== key) return Promise.reject(childDetached(sessionId));
  const log = logOf(raw, key);
  const timeout = options.timeout ?? 10;
  watchLoss(state, raw);
  return new Promise((resolve, reject) => {
    let settled = false;
    let stopTimer = () => {};
    let stopListening = () => {};
    const finish = (error: Error | null, event: RawEvent | null) => {
      if (settled) return;
      settled = true;
      log.waiters.delete(waiter);
      stopTimer();
      stopListening();
      if (error !== null) reject(error);
      else resolve(plain(event as RawEvent));
    };
    const waiter: Waiter = { sessionId, matches: wanted, resolve: (event) => finish(null, event), reject: (error) => finish(error, null) };
    log.waiters.add(waiter);
    const ms = timerMs(timeout);
    if (ms !== null) stopTimer = later(ms, () => finish(new BrowseError(`No ${pattern} event came in ${timeout}s`, null, "timeout"), null));
    if (signal !== null) {
      if (signal.aborted) {
        finish(new Cancelled(), null);
        return;
      }
      const stop = () => finish(new Cancelled(), null);
      signal.addEventListener("abort", stop, { once: true });
      stopListening = () => signal.removeEventListener("abort", stop);
    }
  });
}

function watchLoss(state: State, raw: RawSessions): void {
  const browser = state.browser;
  const link = browser?.link ?? null;
  if (browser === null || link === null || raw.watchedLink === link) return;
  raw.watchedLink = link;
  void link.whenLost().then(() => {
    if (raw.watchedLink === link) raw.watchedLink = null;
    const closing = browser.closedByUs;
    for (const key of raw.logs.keys()) {
      failWaiters(raw, key, closing ? new BrowseError("The session closed while cdp wait was waiting", null, "session_closing") : new ConnectionLost());
    }
  });
}

export function sessionInfo(state: State, key: string): Record<string, unknown> {
  const raw = RAW.get(state);
  const current = raw !== undefined && raw.browser === state.browser;
  const attached = current && raw.sessions.has(key);
  const sessionId = attached ? (raw.sessions.get(key) ?? null) : null;
  const log = raw?.logs.get(key);
  const children = current ? [...(raw.children.get(key)?.values() ?? [])].map((child) => ({ ...child })) : [];
  return {
    target: key,
    attached,
    shared: attached && sessionId === null,
    sessionId,
    children,
    buffered: log?.events.length ?? 0,
    dropped: log?.dropped ?? 0,
    next: log?.seq ?? 0,
    waiting: log?.waiters.size ?? 0,
  };
}

export async function resetSession(state: State, key: string): Promise<Record<string, unknown>> {
  const raw = RAW.get(state);
  if (raw === undefined) return { target: key, detached: false, sessionId: null, cleared: 0, childrenDetached: 0, childrenKept: 0 };
  const current = raw.browser === state.browser;
  const sessionId = current ? (raw.sessions.get(key) ?? null) : null;
  const shared = current && sessionId === null ? [...(raw.children.get(key)?.values() ?? [])].filter((child) => child.parent === null).map((child) => child.sessionId) : [];
  const retried = current ? [...(raw.undetached.get(key) ?? [])].filter((child) => !raw.ended.has(child) && !shared.includes(child)) : [];
  const orphans = [...shared, ...retried];
  raw.undetached.delete(key);
  raw.sessions.delete(key);
  raw.reset.delete(key);
  dropOwned(raw, key);
  failWaiters(raw, key, new BrowseError("cdp reset ended this cdp wait", null, "cdp_reset"));
  const log = raw.logs.get(key);
  const cleared = log?.events.length ?? 0;
  if (log !== undefined) {
    raw.chars -= log.chars;
    log.events = [];
    log.chars = 0;
    log.dropped = 0;
  }
  const browser = state.browser;
  const detach = async (session: string): Promise<boolean> => {
    if (!current || browser === null || !browser.alive) return false;
    try {
      await browser.send("Target.detachFromTarget", { sessionId: session }, { timeout: DETACH_TIMEOUT, signal: null });
      return true;
    } catch (error) {
      if (!(error instanceof CdpError) && !(error instanceof Gated) && !(error instanceof BrowseError)) throw error;
      if (error instanceof CdpError && sessionGone(error)) noteEnded(raw, session);
      return false;
    }
  };
  const [detached, ...children] = await Promise.all([sessionId !== null && detach(sessionId), ...orphans.map(detach)]);
  const unconfirmed = orphans.filter((child, index) => children[index] !== true && !raw.ended.has(child));
  if (current && unconfirmed.length > 0) raw.undetached.set(key, new Set(unconfirmed));
  return { target: key, detached: detached === true, sessionId, cleared, childrenDetached: children.filter(Boolean).length, childrenKept: children.filter((done) => !done).length };
}
