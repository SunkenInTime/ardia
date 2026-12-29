import { ALIASES } from "../tables.ts";

export function own<T>(table: Readonly<Record<string, T>>, key: string): T | undefined {
  return Object.hasOwn(table, key) ? table[key] : undefined;
}

export function canonical(word: string): string {
  return own(ALIASES, word) ?? word;
}
