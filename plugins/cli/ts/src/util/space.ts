import { codePoints, joinCodePoints, SPLIT_TEXT } from "./codepoints.ts";

export const SPACE_CLASS = "\\t\\n\\v\\f\\r\\x1c-\\x1f \\x85\\xa0\\u1680\\u2000-\\u200a\\u2028\\u2029\\u202f\\u205f\\u3000";

export function isSpaceCode(code: number): boolean {
  if (code <= 0x20) return code === 0x20 || (code >= 0x09 && code <= 0x0d) || (code >= 0x1c && code <= 0x1f);
  if (code < 0x85) return false;
  return code === 0x85 || code === 0xa0 || code === 0x1680 || (code >= 0x2000 && code <= 0x200a) || code === 0x2028 || code === 0x2029 || code === 0x202f || code === 0x205f || code === 0x3000;
}

export function isSpace(ch: string): boolean {
  return isSpaceCode(ch.codePointAt(0) ?? 0);
}

export function isWhitespace(ch: string): boolean {
  const code = ch.codePointAt(0) ?? 0;
  return isSpaceCode(code) && !(code >= 0x1c && code <= 0x1f);
}

function leadingUnits(text: string, drop: (ch: string) => boolean): number {
  let units = 0;
  for (const point of codePoints(text)) {
    if (!drop(point)) break;
    units += point.length;
  }
  return units;
}

function keptUnits(text: string, drop: (ch: string) => boolean): number {
  const points = codePoints(text);
  let units = text.length;
  for (let index = points.length - 1; index >= 0 && drop(points[index] ?? ""); index -= 1) units -= (points[index] as string).length;
  return units;
}

function pointSlice(text: string, drop: (ch: string) => boolean, fromStart: boolean, fromEnd: boolean): string {
  const chars = codePoints(text);
  let start = 0;
  while (fromStart && start < chars.length && drop(chars[start] ?? "")) start += 1;
  let end = chars.length;
  while (fromEnd && end > start && drop(chars[end - 1] ?? "")) end -= 1;
  return joinCodePoints(chars.slice(start, end));
}

export function rstrip(text: string, drop: (ch: string) => boolean = isSpace): string {
  if (text.includes(SPLIT_TEXT)) return pointSlice(text, drop, false, true);
  return text.slice(0, keptUnits(text, drop));
}

export function lstrip(text: string, drop: (ch: string) => boolean = isSpace): string {
  if (text.includes(SPLIT_TEXT)) return pointSlice(text, drop, true, false);
  return text.slice(leadingUnits(text, drop));
}

export function strip(text: string, drop: (ch: string) => boolean = isSpace): string {
  if (text.includes(SPLIT_TEXT)) return pointSlice(text, drop, true, true);
  const start = leadingUnits(text, drop);
  return start === text.length ? "" : text.slice(start, keptUnits(text, drop));
}

export function trimSpace(text: string): string {
  let start = 0;
  let end = text.length;
  while (start < end && isSpaceCode(text.charCodeAt(start))) start += 1;
  while (end > start && isSpaceCode(text.charCodeAt(end - 1))) end -= 1;
  return start === 0 && end === text.length ? text : text.slice(start, end);
}

export function trimSpaceEnd(text: string): string {
  let end = text.length;
  while (end > 0 && isSpaceCode(text.charCodeAt(end - 1))) end -= 1;
  return end === text.length ? text : text.slice(0, end);
}

export function joinedWords(text: string): string {
  const words: string[] = [];
  let index = 0;
  while (index < text.length) {
    while (index < text.length && isSpaceCode(text.charCodeAt(index))) index += 1;
    const start = index;
    while (index < text.length && !isSpaceCode(text.charCodeAt(index))) index += 1;
    if (index > start) words.push(text.slice(start, index));
  }
  return words.join(" ");
}

const LINE_BREAKS = new Set([0x0a, 0x0b, 0x0c, 0x0d, 0x1c, 0x1d, 0x1e, 0x85, 0x2028, 0x2029]);

export function splitlines(text: string, keepends = false): string[] {
  const out: string[] = [];
  let start = 0;
  let index = 0;
  while (index < text.length) {
    const code = text.charCodeAt(index);
    if (!LINE_BREAKS.has(code)) {
      index += 1;
      continue;
    }
    const end = code === 0x0d && text.charCodeAt(index + 1) === 0x0a ? index + 2 : index + 1;
    out.push(text.slice(start, keepends ? end : index));
    start = end;
    index = end;
  }
  if (start < text.length) out.push(text.slice(start));
  return out;
}
