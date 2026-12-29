import { dumps, Float, type JsonObject, type Value } from "../json.ts";
import { codePoints } from "./codepoints.ts";
import { MAX_INT_DIGITS } from "./numbers.ts";

const SPACE = new Set([" ", "\t", "\n", "\r"]);
const ESCAPES: Record<string, string> = { '"': '"', "\\": "\\", "/": "/", b: "\b", f: "\f", n: "\n", r: "\r", t: "\t" };
const LOAD_DEPTH_LIMIT = 9994;
const DECODE_DEPTH_LIMIT = 9995;

export class JsonDecodeError extends Error {
  readonly pos: number;
  readonly lineno: number;
  readonly colno: number;

  constructor(
    readonly msg: string,
    at?: { pos: number; lineno: number; colno: number },
  ) {
    super(at === undefined ? msg : `${msg}: line ${at.lineno} column ${at.colno} (char ${at.pos})`);
    this.pos = at?.pos ?? 0;
    this.lineno = at?.lineno ?? 1;
    this.colno = at?.colno ?? 1;
  }
}

export class JsonValueError extends Error {}

export class JsonTooDeep extends Error {
  constructor(readonly kind: "array" | "object") {
    super(`maximum recursion depth exceeded while decoding a JSON ${kind} from a unicode string`);
  }
}

export class Refused extends Error {}

export class TooDeepToJudge extends Error {}

type DecodeOptions = {
  depthLimit?: number;
  strict?: { what: string };
  constant?: (token: string) => Value;
  finite?: boolean;
  intTooLong?: (message: string) => Error;
  fromBytes?: boolean;
};

class Stop {
  constructor(readonly at: number) {}
}

const isDigit = (ch: string | undefined) => ch !== undefined && ch >= "0" && ch <= "9";

class Decoder {
  private depth = 0;

  constructor(
    private readonly cp: string[],
    private readonly options: DecodeOptions,
  ) {}

  fail(msg: string, pos: number): never {
    const before = this.cp.slice(0, pos);
    const lineno = before.filter((ch) => ch === "\n").length + 1;
    throw new JsonDecodeError(msg, { pos, lineno, colno: pos - before.lastIndexOf("\n") });
  }

  private refuse(message: string): never {
    throw new Refused(`${this.options.strict?.what} ${message}`);
  }

  space(at: number): number {
    while (at < this.cp.length && SPACE.has(this.cp[at] as string)) at += 1;
    return at;
  }

  private word(at: number, word: string): boolean {
    return this.cp.slice(at, at + word.length).join("") === word;
  }

  private constant(token: string): Value {
    if (this.options.strict !== undefined) this.refuse(`has ${token}, which isn't JSON`);
    if (this.options.constant !== undefined) return this.options.constant(token);
    return new Float(token === "NaN" ? Number.NaN : token === "Infinity" ? Number.POSITIVE_INFINITY : Number.NEGATIVE_INFINITY);
  }

  value(at: number): [Value, number] {
    const ch = this.cp[at];
    if (ch === undefined) throw new Stop(at);
    if (ch === '"') return this.string(at + 1);
    if (ch === "{" || ch === "[") {
      this.depth += 1;
      if (this.depth > (this.options.depthLimit ?? DECODE_DEPTH_LIMIT)) {
        if (this.options.strict !== undefined) this.refuse("is nested deeper than 64 levels");
        throw new JsonTooDeep(ch === "{" ? "object" : "array");
      }
      const found = ch === "{" ? this.object(at + 1) : this.array(at + 1);
      this.depth -= 1;
      return found;
    }
    if (ch === "n" && this.word(at, "null")) return [null, at + 4];
    if (ch === "t" && this.word(at, "true")) return [true, at + 4];
    if (ch === "f" && this.word(at, "false")) return [false, at + 5];
    if (ch === "N" && this.word(at, "NaN")) return [this.constant("NaN"), at + 3];
    if (ch === "I" && this.word(at, "Infinity")) return [this.constant("Infinity"), at + 8];
    if (ch === "-" && this.word(at, "-Infinity")) return [this.constant("-Infinity"), at + 9];
    return this.number(at);
  }

  private number(start: number): [Value, number] {
    const cp = this.cp;
    let at = start;
    if (cp[at] === "-") at += 1;
    if (cp[at] === "0") at += 1;
    else if (isDigit(cp[at])) while (isDigit(cp[at])) at += 1;
    else throw new Stop(start);
    let float = false;
    if (cp[at] === "." && isDigit(cp[at + 1])) {
      float = true;
      at += 2;
      while (isDigit(cp[at])) at += 1;
    }
    if (cp[at] === "e" || cp[at] === "E") {
      let probe = at + 1;
      if (cp[probe] === "-" || cp[probe] === "+") probe += 1;
      if (isDigit(cp[probe])) {
        float = true;
        at = probe;
        while (isDigit(cp[at])) at += 1;
      }
    }
    const literal = cp.slice(start, at).join("");
    return [float ? this.floatOf(literal) : this.intOf(literal), at];
  }

  private floatOf(literal: string): Value {
    const value = Number(literal);
    if (this.options.strict !== undefined && !Number.isFinite(value)) this.refuse(`has the number ${literal.slice(0, 24)}, which is too large for JSON`);
    if (this.options.finite && !Number.isFinite(value)) throw new JsonValueError(`${literal} is too large a number`);
    return new Float(value);
  }

  private intOf(literal: string): Value {
    const count = literal.length - (literal.startsWith("-") ? 1 : 0);
    if (count > MAX_INT_DIGITS) {
      const message = `Exceeds the limit (${MAX_INT_DIGITS} digits) for integer string conversion: value has ${count} digits; use sys.set_int_max_str_digits() to increase the limit`;
      throw this.options.intTooLong?.(message) ?? new JsonValueError(message);
    }
    const value = BigInt(literal);
    if (this.options.strict !== undefined && !Number.isFinite(Number(value))) this.refuse(`has the number ${literal.slice(0, 24)}…, which is too large for JSON`);
    return value;
  }

  private quad(at: number): number | undefined {
    const digits = this.cp.slice(at, at + 4).join("");
    return /^[0-9a-fA-F]{4}$/.test(digits) ? Number.parseInt(digits, 16) : undefined;
  }

  private string(start: number): [string, number] {
    const cp = this.cp;
    const begin = start - 1;
    const parts: string[] = [];
    let end = start;
    for (;;) {
      let next = end;
      let ch: string | undefined;
      for (; next < cp.length; next += 1) {
        ch = cp[next] as string;
        if (ch === '"' || ch === "\\") break;
        if (ch.length === 1 && ch.charCodeAt(0) <= 0x1f) this.fail("Invalid control character at", next);
      }
      if (next >= cp.length) this.fail("Unterminated string starting at", begin);
      parts.push(cp.slice(end, next).join(""));
      next += 1;
      if (ch === '"') return [parts.join(""), next];
      if (next === cp.length) this.fail("Unterminated string starting at", begin);
      const escape = cp[next] as string;
      if (escape !== "u") {
        end = next + 1;
        const simple = ESCAPES[escape];
        if (simple === undefined) this.fail("Invalid \\escape", end - 2);
        parts.push(simple);
        continue;
      }
      end = next + 5;
      const unit = this.quad(next + 1);
      if (unit === undefined) this.fail("Invalid \\uXXXX escape", next);
      let point = unit;
      if (unit >= 0xd800 && unit < 0xdc00 && end + 6 < cp.length && cp[end] === "\\" && cp[end + 1] === "u") {
        const low = this.quad(end + 2);
        if (low === undefined) this.fail("Invalid \\uXXXX escape", end + 1);
        if (low >= 0xdc00 && low < 0xe000) {
          point = 0x10000 + ((unit - 0xd800) << 10) + (low - 0xdc00);
          end += 6;
        }
      }
      parts.push(String.fromCodePoint(point));
    }
  }

  private object(start: number): [Value, number] {
    const pairs: [string, Value][] = [];
    let at = this.space(start);
    if (this.cp[at] !== "}") {
      for (;;) {
        if (this.cp[at] !== '"') this.fail("Expecting property name enclosed in double quotes", at);
        const [key, afterKey] = this.string(at + 1);
        at = this.space(afterKey);
        if (this.cp[at] !== ":") this.fail("Expecting ':' delimiter", at);
        const [item, afterValue] = this.value(this.space(at + 1));
        pairs.push([key, item]);
        at = this.space(afterValue);
        if (this.cp[at] === "}") break;
        if (this.cp[at] !== ",") this.fail("Expecting ',' delimiter", at);
        const comma = at;
        at = this.space(at + 1);
        if (this.cp[at] === "}") this.fail("Illegal trailing comma before end of object", comma);
      }
    }
    const found: JsonObject = new Map();
    for (const [key, item] of pairs) {
      if (this.options.strict !== undefined && found.has(key)) this.refuse(`has the key ${dumps(key, "compact", true)} twice`);
      found.set(key, item);
    }
    return [found, at + 1];
  }

  private array(start: number): [Value, number] {
    const items: Value[] = [];
    let at = this.space(start);
    if (this.cp[at] === "]") return [items, at + 1];
    for (;;) {
      const [item, after] = this.value(at);
      items.push(item);
      at = this.space(after);
      if (this.cp[at] === "]") return [items, at + 1];
      if (this.cp[at] !== ",") this.fail("Expecting ',' delimiter", at);
      const comma = at;
      at = this.space(at + 1);
      if (this.cp[at] === "]") this.fail("Illegal trailing comma before end of array", comma);
    }
  }

  decode(): Value {
    if (!this.options.fromBytes && this.cp[0] === "\ufeff") this.fail("Unexpected UTF-8 BOM (decode using utf-8-sig)", 0);
    try {
      const [found, after] = this.value(this.space(0));
      const end = this.space(after);
      if (end !== this.cp.length) this.fail("Extra data", end);
      return found;
    } catch (error) {
      if (error instanceof Stop) this.fail("Expecting value", error.at);
      throw error;
    }
  }
}

export function decodeJson(text: string, options: DecodeOptions = {}): Value {
  return new Decoder(codePoints(text), options).decode();
}

export function loadJson(text: string, options: Omit<DecodeOptions, "depthLimit" | "intTooLong" | "fromBytes"> = {}): Value {
  try {
    return decodeJson(text, { ...options, depthLimit: LOAD_DEPTH_LIMIT, intTooLong: (message) => new JsonDecodeError(message) });
  } catch (error) {
    if (error instanceof JsonTooDeep) throw new JsonDecodeError(error.message);
    if (error instanceof RangeError) throw new TooDeepToJudge();
    throw error;
  }
}

export function noConstants(token: string): never {
  throw new JsonValueError(`${token} isn't valid JSON`);
}

export function parseConfigJson(text: string): Value {
  return decodeJson(text, { constant: noConstants, finite: true });
}

function utf8Need(lead: number, surrogatePass: boolean): [number, number, number] {
  if (lead >= 0xc2 && lead <= 0xdf) return [1, 0x80, 0xbf];
  if (lead === 0xe0) return [2, 0xa0, 0xbf];
  if (lead === 0xed) return [2, 0x80, surrogatePass ? 0xbf : 0x9f];
  if (lead >= 0xe1 && lead <= 0xef) return [2, 0x80, 0xbf];
  if (lead === 0xf0) return [3, 0x90, 0xbf];
  if (lead === 0xf4) return [3, 0x80, 0x8f];
  if (lead >= 0xf1 && lead <= 0xf3) return [3, 0x80, 0xbf];
  return [0, 0, 0];
}

type Utf8Failure = { start: number; end: number; reason: string };

export function utf8Failure(bytes: Uint8Array, surrogatePass = false): Utf8Failure | undefined {
  for (let at = 0; at < bytes.length; ) {
    const lead = bytes[at] as number;
    if (lead < 0x80) {
      at += 1;
      continue;
    }
    const [more, low, high] = utf8Need(lead, surrogatePass);
    if (more === 0) return { start: at, end: at + 1, reason: "invalid start byte" };
    for (let index = 1; index <= more; index += 1) {
      const byte = bytes[at + index];
      const [min, max] = index === 1 ? [low, high] : [0x80, 0xbf];
      if (byte === undefined) return { start: at, end: bytes.length, reason: "unexpected end of data" };
      if (byte < min || byte > max) return { start: at, end: at + index, reason: "invalid continuation byte" };
    }
    at += more + 1;
  }
  return undefined;
}

export function utf8DecodeMessage(bytes: Uint8Array, failure: Utf8Failure): string {
  const lead = bytes[failure.start] as number;
  const where =
    failure.end - failure.start === 1
      ? `byte 0x${lead.toString(16).padStart(2, "0")} in position ${failure.start}`
      : `bytes in position ${failure.start}-${failure.end - 1}`;
  return `'utf-8' codec can't decode ${where}: ${failure.reason}`;
}
