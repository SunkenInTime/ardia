import { codePoints } from "./codepoints.ts";
import { TypedError } from "./exceptions.ts";
import { reprText } from "./repr.ts";
import { isWhitespace, strip } from "./space.ts";
import { decimalValue, isDigitCode } from "./unicode.ts";

export const MAX_INT_DIGITS = 4300;

function tooManyDigits(count: number): TypedError {
  return new TypedError("ValueError", `Exceeds the limit (${MAX_INT_DIGITS} digits) for integer string conversion: value has ${count} digits; use sys.set_int_max_str_digits() to increase the limit`);
}

function asciiDigits(body: string): string | undefined {
  let digits = "";
  let previousUnderscore = true;
  for (const point of codePoints(body)) {
    if (point === "_") {
      if (previousUnderscore) return undefined;
      previousUnderscore = true;
      continue;
    }
    const value = decimalValue(point.codePointAt(0) as number);
    if (value < 0) return undefined;
    digits += String.fromCharCode(0x30 + value);
    previousUnderscore = false;
  }
  return digits === "" || previousUnderscore ? undefined : digits;
}

function signedDigits(text: string): { sign: bigint; digits: string | undefined } {
  const body = strip(text, isWhitespace);
  const negative = body.startsWith("-");
  return { sign: negative ? -1n : 1n, digits: asciiDigits(negative || body.startsWith("+") ? body.slice(1) : body) };
}

export function tryParseInt(text: string): bigint | undefined {
  const { sign, digits } = signedDigits(text);
  return digits === undefined || digits.length > MAX_INT_DIGITS ? undefined : sign * BigInt(digits);
}

export function parseIntText(text: string): bigint {
  const { sign, digits } = signedDigits(text);
  if (digits === undefined) throw new TypedError("ValueError", `invalid literal for int() with base 10: ${reprText(text)}`);
  if (digits.length > MAX_INT_DIGITS) throw tooManyDigits(digits.length);
  return sign * BigInt(digits);
}

export function decimalDigits(text: string): string | undefined {
  let digits = "";
  for (const point of codePoints(text)) {
    const value = decimalValue(point.codePointAt(0) as number);
    if (value < 0) return undefined;
    digits += String.fromCharCode(0x30 + value);
  }
  return digits;
}

export function isDigits(text: string): boolean {
  if (text === "") return false;
  for (const ch of text) if (!isDigitCode(ch.codePointAt(0) as number)) return false;
  return true;
}

export function intOfDigits(text: string): bigint {
  const digits = decimalDigits(text);
  if (digits === undefined) throw new TypedError("ValueError", `invalid literal for int() with base 10: ${reprText(text)}`);
  if (digits.length > MAX_INT_DIGITS) throw tooManyDigits(digits.length);
  return BigInt(digits === "" ? "0" : digits);
}

const FLOAT_SHAPE = /^([0-9_]*)(?:\.([0-9_]*))?(?:[eE]([+-]?)([0-9_]+))?$/;

function underscoredDigits(part: string): string | undefined {
  if (part === "") return "";
  if (part.startsWith("_") || part.endsWith("_") || part.includes("__")) return undefined;
  return part.replaceAll("_", "");
}

export function tryParseFloat(text: string): number | undefined {
  const body = strip(text, isWhitespace);
  const negative = body.startsWith("-");
  const signless = negative || body.startsWith("+") ? body.slice(1) : body;
  let ascii = "";
  for (const point of codePoints(signless)) {
    const code = point.codePointAt(0) as number;
    if (code < 0x80) {
      ascii += point;
      continue;
    }
    const value = decimalValue(code);
    if (value < 0) return undefined;
    ascii += String.fromCharCode(0x30 + value);
  }
  const lowered = ascii.toLowerCase();
  if (lowered === "inf" || lowered === "infinity") return negative ? -Infinity : Infinity;
  if (lowered === "nan") return Number.NaN;
  const shape = FLOAT_SHAPE.exec(ascii);
  if (shape === null) return undefined;
  const [, whole = "", fraction, expSign = "", exponent] = shape;
  const wholeDigits = underscoredDigits(whole);
  const fractionDigits = fraction === undefined ? "" : underscoredDigits(fraction);
  if (wholeDigits === undefined || fractionDigits === undefined || (wholeDigits === "" && fractionDigits === "")) return undefined;
  const exponentDigits = exponent === undefined ? "" : underscoredDigits(exponent);
  if (exponentDigits === undefined) return undefined;
  const value = Number(`${wholeDigits || "0"}.${fractionDigits || "0"}${exponent === undefined ? "" : `e${expSign}${exponentDigits}`}`);
  return negative ? -value : value;
}

export function parseFloatText(text: string): number {
  const value = tryParseFloat(text);
  if (value === undefined) throw new TypedError("ValueError", `could not convert string to float: ${reprText(text)}`);
  return value;
}

function exactDigits(value: number): { digits: string; point: number } {
  const view = new DataView(new ArrayBuffer(8));
  view.setFloat64(0, value);
  const bits = view.getBigUint64(0);
  const exponentBits = Number((bits >> 52n) & 0x7ffn);
  const fraction = bits & ((1n << 52n) - 1n);
  const mantissa = exponentBits === 0 ? fraction : fraction | (1n << 52n);
  const exponent = (exponentBits === 0 ? 1 : exponentBits) - 1075;
  if (exponent >= 0) {
    const digits = (mantissa << BigInt(exponent)).toString();
    return { digits, point: digits.length };
  }
  const scaled = (mantissa * 5n ** BigInt(-exponent)).toString();
  return { digits: scaled, point: scaled.length + exponent };
}

export function fixed(value: number, digits: number): string {
  const negative = value < 0 || Object.is(value, -0);
  const exact = exactDigits(Math.abs(value));
  const scaled = BigInt(exact.digits);
  const shift = exact.digits.length - exact.point - digits;
  let quotient = scaled;
  if (shift > 0) {
    const divisor = 10n ** BigInt(shift);
    quotient = scaled / divisor;
    const twiceRemainder = 2n * (scaled % divisor);
    if (twiceRemainder > divisor || (twiceRemainder === divisor && (quotient & 1n) === 1n)) quotient += 1n;
  } else quotient = scaled * 10n ** BigInt(-shift);
  const text = quotient.toString().padStart(digits + 1, "0");
  const shown = digits > 0 ? `${text.slice(0, -digits)}.${text.slice(-digits)}` : text;
  return (negative ? "-" : "") + shown;
}

function roundedDigits(value: number, precision: number): { digits: string; exponent: number } {
  const { digits, point } = exactDigits(value);
  const start = digits.search(/[1-9]/);
  const significant = digits.slice(start);
  let exponent = point - start - 1;
  let kept = significant.slice(0, precision).padEnd(precision, "0");
  const rest = significant.slice(precision);
  const first = rest.charCodeAt(0) - 48;
  const beyond = /[1-9]/.test(rest.slice(1));
  const odd = (kept.charCodeAt(precision - 1) - 48) % 2 === 1;
  if (rest !== "" && (first > 5 || (first === 5 && (beyond || odd)))) {
    const bumped = (BigInt(kept) + 1n).toString();
    if (bumped.length > precision) {
      exponent += 1;
      kept = bumped.slice(0, precision);
    } else kept = bumped;
  }
  return { digits: kept, exponent };
}

function trimZeros(text: string): string {
  return text.includes(".") ? text.replace(/\.?0+$/, "") : text;
}

export function formatG(value: number, precision = 6): string {
  if (Number.isNaN(value)) return "nan";
  if (!Number.isFinite(value)) return value > 0 ? "inf" : "-inf";
  const sign = value < 0 || Object.is(value, -0) ? "-" : "";
  if (value === 0) return `${sign}0`;
  const wanted = precision === 0 ? 1 : precision;
  const { digits, exponent } = roundedDigits(Math.abs(value), wanted);
  if (exponent < -4 || exponent >= wanted) {
    const mantissa = trimZeros(digits.length > 1 ? `${digits[0]}.${digits.slice(1)}` : digits);
    return `${sign}${mantissa}e${exponent < 0 ? "-" : "+"}${String(Math.abs(exponent)).padStart(2, "0")}`;
  }
  if (exponent < 0) return `${sign}${trimZeros(`0.${"0".repeat(-exponent - 1)}${digits}`)}`;
  const whole = digits.slice(0, exponent + 1);
  const rest = digits.slice(exponent + 1);
  return `${sign}${trimZeros(rest === "" ? whole : `${whole}.${rest}`)}`;
}

export function roundHalfEven(value: number): number {
  if (!Number.isFinite(value)) return value;
  const floor = Math.floor(value);
  const difference = value - floor;
  if (difference < 0.5) return floor;
  if (difference > 0.5) return floor + 1;
  return floor % 2 === 0 ? floor : floor + 1;
}

export function roundTo(value: number, digits: number): number {
  if (!Number.isFinite(value) || value === 0) return value;
  const rounded = Number(fixed(value, digits));
  return rounded === 0 && (value < 0 || Object.is(value, -0)) ? -0 : rounded;
}

export function groupThousands(digits: string): string {
  const negative = digits.startsWith("-");
  const body = negative ? digits.slice(1) : digits;
  const point = body.indexOf(".");
  const whole = point < 0 ? body : body.slice(0, point);
  let grouped = "";
  for (let index = 0; index < whole.length; index += 1) {
    if (index > 0 && (whole.length - index) % 3 === 0) grouped += ",";
    grouped += whole[index];
  }
  return (negative ? "-" : "") + grouped + (point < 0 ? "" : body.slice(point));
}

export function zeroPad(value: bigint | number, width: number): string {
  const text = typeof value === "bigint" ? value.toString() : String(value);
  const negative = text.startsWith("-");
  const body = negative ? text.slice(1) : text;
  return (negative ? "-" : "") + body.padStart(width - (negative ? 1 : 0), "0");
}
