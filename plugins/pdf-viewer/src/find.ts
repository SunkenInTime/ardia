import type { FindMatch } from "./types.ts";

export function compareFindMatch(a: FindMatch, b: FindMatch): number {
  return a.page - b.page || a.index - b.index;
}

export function mergeFindMatches(existing: FindMatch[], incoming: FindMatch[]): { matches: FindMatch[]; appended: boolean } {
  if (incoming.length === 0) return { matches: existing, appended: true };
  if (incoming.length > 1) incoming.sort(compareFindMatch);
  if (existing.length === 0) return { matches: incoming, appended: true };
  if (compareFindMatch(existing[existing.length - 1], incoming[0]) <= 0) {
    return { matches: existing.concat(incoming), appended: true };
  }
  const merged = new Array<FindMatch>(existing.length + incoming.length);
  let i = 0;
  let j = 0;
  let k = 0;
  while (i < existing.length && j < incoming.length) {
    merged[k++] = compareFindMatch(existing[i], incoming[j]) <= 0 ? existing[i++] : incoming[j++];
  }
  while (i < existing.length) merged[k++] = existing[i++];
  while (j < incoming.length) merged[k++] = incoming[j++];
  return { matches: merged, appended: false };
}

export function findMatchIndex(matches: FindMatch[], target: FindMatch): number {
  let lo = 0;
  let hi = matches.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if (compareFindMatch(matches[mid], target) < 0) lo = mid + 1;
    else hi = mid;
  }
  if (lo < matches.length && matches[lo].page === target.page && matches[lo].index === target.index) return lo;
  return -1;
}

export function firstMatchAtOrAfter(matches: FindMatch[], page: number): number {
  let lo = 0;
  let hi = matches.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if (matches[mid].page < page) lo = mid + 1;
    else hi = mid;
  }
  return lo < matches.length ? lo : 0;
}
