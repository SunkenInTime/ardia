import { sessionOwner } from "../cdp/raw.ts";
import { LISTENING_CDP } from "../commands/cdp-args.ts";
import { cdpTarget, parseCdp } from "../commands/cdp.ts";
import { notesTab } from "../commands/notes.ts";
import { parse } from "../commands/parse.ts";
import { type State, targetByPrefix } from "../state/state.ts";
import type { Keys } from "./scheduler.ts";

export const SESSION_LANE = "session";
export const BROWSER_TARGET = "browser";
export const EXCLUSIVE: ReadonlySet<string> = new Set([
  "close", "batch", "script", "flow", "auth", "open", "tab", "window", "state", "cookies", "set", "clipboard", "stream", "record", "trace", "profiler",
  "network", "plugin", "diff", "addinitscript", "removeinitscript", "frame", "highlight", "react", "vitals", "a11y", "upload", "download",
]);
const CLEAR_FLAGS = { "--clear": "bool" } as const;

export type TabLane = { kind: "tab"; primary: boolean; keys: Keys; bound: () => string | null };
export type Lane = { kind: "read" } | { kind: "exclusive" } | TabLane;

export function tabNamed(state: State, ref: string): string | null {
  const labelled = state.labels.get(ref);
  if (labelled !== undefined) return labelled;
  for (const [targetId, tab] of state.tabIds) if (tab === ref && state.targetInfos.has(targetId)) return targetId;
  return state.targetInfos.has(ref) ? ref : targetByPrefix(state.targetInfos.keys(), ref);
}

function currentReadable(state: State): boolean {
  const current = state.current;
  if (state.lost || !state.connected || current === null || !state.targetInfos.has(current)) return false;
  const page = state.pages.get(current);
  return page !== undefined && page.runtimeOn && state.attachedFully(page);
}

export function primaryKeys(state: State): Keys {
  return () => (state.current === null ? [SESSION_LANE] : [SESSION_LANE, state.current]);
}

function primaryLane(state: State): TabLane {
  return { kind: "tab", primary: true, keys: primaryKeys(state), bound: () => null };
}

function explicitLane(state: State, ref: string): TabLane {
  let resolved: string | null = null;
  return {
    kind: "tab",
    primary: false,
    keys: () => {
      resolved = tabNamed(state, ref);
      if (resolved === null) return null;
      return resolved === state.current || state.current === null ? [SESSION_LANE, resolved] : [resolved];
    },
    bound: () => resolved,
  };
}

function parsedOrNull<T>(read: () => T): T | null {
  try {
    return read();
  } catch {
    return null;
  }
}

function listenable(state: State, key: string | null): boolean {
  if (state.lost || !state.connected) return false;
  if (key === BROWSER_TARGET) return true;
  if (key !== null) {
    const named = tabNamed(state, key);
    return named !== null && state.targetInfos.has(named);
  }
  const resolved = state.current;
  return resolved !== null && state.targetInfos.has(resolved);
}

function readsWithoutClearing(words: readonly string[]): boolean {
  const parsed = parsedOrNull(() => parse(words, CLEAR_FLAGS));
  return parsed !== null && parsed[0]["clear"] !== true;
}

export function laneOf(name: string, words: readonly string[], state: State): Lane {
  if (name === "session" && words.length === 1 && words[0] === "info") return { kind: "read" };
  if ((name === "console" || name === "errors") && readsWithoutClearing(words) && currentReadable(state)) return { kind: "read" };
  if (EXCLUSIVE.has(name)) return { kind: "exclusive" };
  if (name === "click" && words.some((word) => word === "--new-tab" || word.startsWith("--new-tab="))) return { kind: "exclusive" };
  if (name === "cdp") {
    const parsed = parsedOrNull(() => parseCdp(words));
    if (parsed === null) return { kind: "exclusive" };
    const target = parsedOrNull(() => cdpTarget(parsed.options));
    const session = typeof parsed.options["cdp_session"] === "string" ? parsed.options["cdp_session"] : null;
    const key = target ?? (session === null ? null : sessionOwner(state, session));
    if (LISTENING_CDP.has(parsed.sub) && listenable(state, key)) return { kind: "read" };
    if (key === null) return session === null ? primaryLane(state) : { kind: "exclusive" };
    if (key === BROWSER_TARGET) return { kind: "exclusive" };
    return explicitLane(state, key);
  }
  if (name === "notes") {
    const tab = parsedOrNull(() => notesTab(words));
    if (tab === null) return { kind: "exclusive" };
    if (tab.tab !== null) return explicitLane(state, tab.tab);
  }
  return primaryLane(state);
}
