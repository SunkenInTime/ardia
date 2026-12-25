import { has, own, putOwn, type ScopeState, type SyncRecord } from "./scopeState.ts";

export function visible(state: ScopeState, prefix: string): Map<string, unknown> {
  const out = new Map<string, unknown>();
  const { records } = state;
  for (const key in records) {
    if (!key.startsWith(prefix)) continue;
    const value = records[key]!.v;
    if (value !== null) out.set(key, value);
  }
  return out;
}

const baseWrites = new WeakMap<ScopeState, Map<string, number>>();

export function baseWritesUnder(state: ScopeState, prefix: string): number {
  let counts = baseWrites.get(state);
  if (!counts) baseWrites.set(state, (counts = new Map()));
  const count = counts.get(prefix);
  if (count !== undefined) return count;
  counts.set(prefix, 0);
  return 0;
}

function countBaseWrite(state: ScopeState, key: string) {
  baseWrites.get(state)?.forEach((count, prefix, counts) => {
    if (key.startsWith(prefix)) counts.set(prefix, count + 1);
  });
}

export function putRecord(state: ScopeState, key: string, record: SyncRecord) {
  if (own(state.skippedOversized, key) !== record.h) delete state.skippedOversized?.[key];
  putOwn(state.records, key, record);
}

export function dropRecord(state: ScopeState, key: string) {
  if (!has(state.records, key)) return;
  delete state.skippedOversized?.[key];
  delete state.records[key];
}

type PrefixKeys = { live: Set<string>; listed: string[] | null };
const baseIndexes = new WeakMap<ScopeState, Map<string, PrefixKeys>>();

export function baseKeysWith(state: ScopeState, prefix: string): readonly string[] {
  let byPrefix = baseIndexes.get(state);
  if (!byPrefix) baseIndexes.set(state, (byPrefix = new Map()));
  let keys = byPrefix.get(prefix);
  if (!keys) {
    const live = new Set<string>();
    for (const key in state.base) if (key.startsWith(prefix)) live.add(key);
    byPrefix.set(prefix, (keys = { live, listed: null }));
  }
  return (keys.listed ??= [...keys.live]);
}

export function putBase(state: ScopeState, key: string, json: string) {
  const known = own(state.base, key);
  if (known === json) return;
  putOwn(state.base, key, json);
  countBaseWrite(state, key);
  if (known !== undefined) return;
  baseIndexes.get(state)?.forEach((keys, prefix) => {
    if (!key.startsWith(prefix)) return;
    keys.live.add(key);
    keys.listed = null;
  });
}

export function dropBase(state: ScopeState, key: string) {
  if (!has(state.base, key)) return;
  delete state.base[key];
  countBaseWrite(state, key);
  baseIndexes.get(state)?.forEach((keys) => {
    if (keys.live.delete(key)) keys.listed = null;
  });
}
