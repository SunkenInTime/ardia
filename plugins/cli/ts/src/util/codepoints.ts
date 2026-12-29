import { decimalValue } from "./unicode.ts";

export const SPLIT = 0xffff;
export const SPLIT_TEXT = String.fromCharCode(SPLIT);
const SPLIT_AFTER_HIGH = /([\ud800-\udbff])\uffff/g;

export function isHigh(unit: number): boolean {
  return unit >= 0xd800 && unit < 0xdc00;
}

export function isLow(unit: number): boolean {
  return unit >= 0xdc00 && unit < 0xe000;
}

export function splitsAfterHigh(unit: number): boolean {
  return isLow(unit) || unit === SPLIT;
}

export function joinSplit(left: string, right: string): string {
  if (left === "" || right === "") return left + right;
  return isHigh(left.charCodeAt(left.length - 1)) && splitsAfterHigh(right.charCodeAt(0)) ? left + SPLIT_TEXT + right : left + right;
}

export function joinCodePoints(points: string[]): string {
  let out = "";
  for (const point of points) out = joinSplit(out, point);
  return out;
}

export function codePoints(text: string): string[] {
  const out: string[] = [];
  for (let at = 0; at < text.length; ) {
    const unit = text.charCodeAt(at);
    if (isHigh(unit)) {
      const next = text.charCodeAt(at + 1);
      if (next === SPLIT) {
        out.push(text[at] as string);
        at += 2;
        continue;
      }
      if (isLow(next)) {
        out.push(text.slice(at, at + 2));
        at += 2;
        continue;
      }
    }
    out.push(text[at] as string);
    at += 1;
  }
  return out;
}

function pointWidth(text: string, at: number): number {
  return isHigh(text.charCodeAt(at)) && splitsAfterHigh(text.charCodeAt(at + 1)) ? 2 : 1;
}

export function codePointCount(text: string): number {
  let count = 0;
  for (let at = 0; at < text.length; count += 1) at += pointWidth(text, at);
  return count;
}

export function headPoints(text: string, size: number): string {
  if (text.length <= size) return text;
  let units = 0;
  for (let count = 0; count < size && units < text.length; count += 1) units += pointWidth(text, units);
  return text.slice(0, units);
}

export function compareText(left: string, right: string): number {
  const a = codePoints(left);
  const b = codePoints(right);
  for (let index = 0; index < Math.min(a.length, b.length); index += 1) {
    const difference = ((a[index] as string).codePointAt(0) as number) - ((b[index] as string).codePointAt(0) as number);
    if (difference !== 0) return difference;
  }
  return a.length - b.length;
}

export function alignRight(text: string, width: number): string {
  return " ".repeat(Math.max(0, width - codePointCount(text))) + text;
}

export function alignLeft(text: string, width: number): string {
  return text + " ".repeat(Math.max(0, width - codePointCount(text)));
}

export function plain(text: string): string {
  return text.includes(SPLIT_TEXT) ? text.replace(SPLIT_AFTER_HIGH, "$1") : text;
}

export function utf8(text: string): Buffer {
  return Buffer.from(plain(text), "utf8");
}

export function hasLoneSurrogate(text: string): boolean {
  for (let index = 0; index < text.length; index += 1) {
    const unit = text.charCodeAt(index);
    if (isHigh(unit) && isLow(text.charCodeAt(index + 1))) index += 1;
    else if (isHigh(unit) || isLow(unit)) return true;
  }
  return false;
}

export function isDecimal(ch: string): boolean {
  return decimalValue(ch.codePointAt(0) ?? -1) >= 0;
}

export function decimalDigit(ch: string): number | undefined {
  const value = decimalValue(ch.codePointAt(0) ?? -1);
  return value < 0 ? undefined : value;
}
