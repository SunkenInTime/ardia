import { Clock } from "../hlc.ts";
import { canonical } from "../canon.ts";
import { restoreJournal } from "../scope.ts";
import { dropBase, putBase, putRecord } from "../scopeKeys.ts";
import { emptyScope, type Listing, type LogFile, type ScopeState } from "../scopeState.ts";
import type { Ack, BookmarkOp, PendingLogin, PendingSend } from "./adapters.ts";

export type Host = {
  now?(): string;
  chainStatus(): string;
  read(scope: string, knownJSON: string, mode?: "recovery"): string;
  write(scope: string, payload: string, notAfterMs?: number): string;
  remove(scope: string, idsJSON: string): string;
  persistJournal(scope: string, batchesJSON: string): string;
  saveState(stateJSON: string, seqsJSON: string): string;
};

export type CompanionState = {
  v: 1;
  device: string;
  folder?: string;
  clock: string | null;
  scopes: Record<string, ScopeState>;
  sends: PendingSend[];
  acks: Ack[];
  bookmarks: BookmarkOp[];
  logins?: PendingLogin[];
  floors: Record<string, Record<string, number>>;
  pulled: Record<string, true>;
  visited?: Record<string, Record<string, number>>;
  due?: Record<string, Record<string, true>>;
  removals?: Record<string, string[]>;
  ghosts?: { id: string; since: number }[];
  sent?: Record<string, number>;
  publishedSends?: Record<string, number>;
};

let companion: CompanionState | null = null;
let savedJSON = "";
let savedPrint = "";
let viewJSON = "";

export const host = (): Host => {
  const h = (globalThis as { __host?: Host }).__host;
  if (!h) throw new Error("the sync host isn't registered");
  return h;
};

export async function readCarrier(scope: string, known: string[], mode?: "recovery"): Promise<Listing> {
  const listing = JSON.parse(host().read(scope, JSON.stringify(known), mode)) as Listing | { error: "TimeoutError" | "AbortError" };
  if ("error" in listing) throw Object.assign(new Error(listing.error), { name: listing.error });
  return listing;
}

export function loaded(): CompanionState {
  if (!companion) throw new Error("the companion isn't loaded");
  return companion;
}

const freshState = (device: string): CompanionState => ({ v: 1, device, clock: null, scopes: {}, sends: [], acks: [], bookmarks: [], floors: {}, pulled: {} });

export function companionLoad(input: { device: string; folder?: string; state?: CompanionState | null; journal?: Record<string, LogFile[]> | null; fresh?: boolean; ghosts?: string[] }) {
  if (!input.state && !input.fresh) throw new Error("no saved state for this device");
  if (input.state && (input.state.v !== 1 || input.state.device !== input.device || !input.state.scopes || typeof input.state.scopes !== "object")) {
    throw new Error("the saved state belongs to another device or version");
  }
  const state = input.state ?? freshState(input.device);
  state.sends ??= [];
  state.acks ??= [];
  state.bookmarks ??= [];
  state.logins ??= [];
  state.floors ??= {};
  state.pulled ??= {};
  state.scopes ??= {};
  for (const scope of Object.values(state.scopes)) {
    if (!scope.removedRecoveryInspected) continue;
    scope.recoveryInspected ??= scope.removedRecoveryInspected;
    delete scope.removedRecoveryInspected;
  }
  state.visited ??= {};
  state.due ??= {};
  state.removals ??= {};
  state.ghosts ??= [];
  state.sent ??= {};
  for (const id of input.ghosts ?? []) if (id !== input.device && !state.ghosts.some((g) => g.id === id)) state.ghosts.push({ id, since: Date.now() });
  const clock = new Clock(input.device, state.clock);
  let restored = false;
  for (const [scope, batches] of Object.entries(input.journal ?? {})) {
    const mine = (Array.isArray(batches) ? batches : []).filter((f) => f && f.device === input.device);
    if (!mine.length) continue;
    restoreJournal((state.scopes[scope] ??= emptyScope()), mine, clock, 0);
    restored = true;
  }
  if (restored) state.clock = clock.last;
  companion = state;
  savedJSON = "";
  savedPrint = "";
  viewJSON = "";
  if (input.folder !== undefined && state.folder !== input.folder) {
    try {
      if (!companionChangeFolder({ folder: input.folder }).saved) return { device: state.device, scopes: Object.keys(state.scopes).length, saved: false };
    } catch {
      return { device: state.device, scopes: Object.keys(state.scopes).length, saved: false };
    }
  }
  return { device: state.device, scopes: Object.keys(state.scopes).length, saved: true };
}

export function companionUnload() {
  companion = null;
  savedJSON = "";
  savedPrint = "";
  viewJSON = "";
  return true;
}

export function companionForgetView() {
  viewJSON = "";
  return true;
}

export function companionChangeFolder(input?: { folder?: string }) {
  const c = loaded();
  const clock = new Clock(c.device, c.clock);
  const scopes = Object.fromEntries(Object.entries(c.scopes).map(([name, previous]) => {
    const state = emptyScope();
    restoreJournal(state, (previous.journal ?? []).filter((batch) => batch.device === c.device), clock);
    state.seq = Math.max(state.seq, previous.seq);
    state.outbox = [...previous.outbox];
    for (const [key, stamp] of Object.entries(previous.skippedOversized ?? {})) {
      const record = previous.records[key];
      if (record?.h === stamp) state.outbox.push({ k: key, h: stamp, v: record.v });
    }
    for (const op of state.outbox) {
      clock.observe(op.h);
      putRecord(state, op.k, { h: op.h, v: op.v, o: [c.device, state.seq + 1] });
      if (op.v === null) dropBase(state, op.k);
      else putBase(state, op.k, canonical(op.v));
    }
    return [name, state];
  }));
  const previousJSON = savedJSON;
  const previousPrint = savedPrint;
  const previousView = viewJSON;
  companion = {
    ...c,
    scopes,
    clock: clock.last,
    ...(input?.folder !== undefined ? { folder: input.folder } : {}),
    floors: {},
    pulled: {},
    visited: {},
    due: {},
    removals: {},
  };
  viewJSON = "";
  let saved = false;
  try {
    saved = save(true);
    return { saved };
  } finally {
    if (!saved) {
      companion = c;
      savedJSON = previousJSON;
      savedPrint = previousPrint;
      viewJSON = previousView;
    }
  }
}

function fingerprint(c: CompanionState): string {
  const scopes = Object.keys(c.scopes)
    .sort()
    .map((name) => {
      const s = c.scopes[name]!;
      return [
        name, s.seq, s.journal, s.recoveryInspected, s.outbox.length, Object.keys(s.files).length,
        s.pending, Object.keys(s.damaged).length, s.unapplied.length, s.joined, s.vv, s.extra, s.seen, s.skippedOversized,
      ];
    });
  return JSON.stringify([c.folder, c.clock, scopes, c.sends, c.acks, c.bookmarks, c.logins, c.floors, c.pulled, c.visited, c.due, c.removals, c.ghosts, c.sent, c.publishedSends]);
}

export function save(force = false): boolean {
  const c = loaded();
  const print = fingerprint(c);
  if (!force && savedJSON && print === savedPrint) return true;
  const json = JSON.stringify(c);
  if (json === savedJSON) {
    savedPrint = print;
    return true;
  }
  const seqs = Object.fromEntries(Object.entries(c.scopes).map(([scope, s]) => [scope, s.seq]));
  savedPrint = "";
  if (host().saveState(json, JSON.stringify(seqs)) !== "ok") return false;
  savedJSON = json;
  savedPrint = print;
  return true;
}

export function viewIsNew(json: string): boolean {
  if (json === viewJSON) return false;
  viewJSON = json;
  return true;
}
