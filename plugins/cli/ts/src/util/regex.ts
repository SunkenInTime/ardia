import { codePoints } from "./codepoints.ts";
import { CliError } from "./exceptions.ts";
import { SPACE_CLASS } from "./space.ts";
import { decimalValue } from "./unicode.ts";

export class PatternError extends CliError {
  constructor(message: string) {
    super(message, 1, "invalid_value");
  }
}

const UNICODE_SPACES = [
  0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x1c, 0x1d, 0x1e, 0x1f, 0x20, 0x85, 0xa0, 0x1680, 0x2000, 0x2001, 0x2002, 0x2003, 0x2004, 0x2005,
  0x2006, 0x2007, 0x2008, 0x2009, 0x200a, 0x2028, 0x2029, 0x202f, 0x205f, 0x3000,
];
const ASCII_SPACES = [0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x20];
const SIMPLE_ESCAPES: Record<string, number> = { n: 0x0a, t: 0x09, r: 0x0d, f: 0x0c, v: 0x0b, a: 0x07 };
const QUANTIFIER = /^\{(\d*)(,(\d*))?\}/u;
const GROUP_OPENERS = ["(?:", "(?=", "(?!", "(?<=", "(?<!"];

type Item = { kind: "char"; code: number } | { kind: "set"; body: string } | { kind: "negset"; body: string };

function literal(code: number): string {
  return `\\u{${code.toString(16)}}`;
}

function spacesBody(ascii: boolean): string {
  return (ascii ? ASCII_SPACES : UNICODE_SPACES).map(literal).join("");
}

function classEscape(letter: string, ascii: boolean): Item | undefined {
  switch (letter) {
    case "d":
      return { kind: "set", body: ascii ? "0-9" : "\\p{Nd}" };
    case "D":
      return ascii ? { kind: "negset", body: "0-9" } : { kind: "set", body: "\\P{Nd}" };
    case "s":
      return { kind: "set", body: spacesBody(ascii) };
    case "S":
      return { kind: "negset", body: spacesBody(ascii) };
    case "w":
      return { kind: "set", body: ascii ? "A-Za-z0-9_" : "\\p{L}\\p{N}_" };
    case "W":
      return { kind: "negset", body: ascii ? "A-Za-z0-9_" : "\\p{L}\\p{N}_" };
    default:
      return undefined;
  }
}

function unsupported(what: string): never {
  throw new PatternError(`schema pattern uses unsupported syntax (${what})`);
}

function hexEscape(points: string[], at: number, digits: number): [number, number] {
  const text = points.slice(at, at + digits).join("");
  if (text.length !== digits || !/^[0-9a-fA-F]+$/u.test(text)) unsupported("a short hex escape");
  return [Number.parseInt(text, 16), at + digits];
}

function escapedCode(points: string[], at: number, inClass: boolean): [number, number] | undefined {
  const letter = points[at] as string;
  if (letter === "x") return hexEscape(points, at + 1, 2);
  if (letter === "u") return hexEscape(points, at + 1, 4);
  if (letter === "U") return hexEscape(points, at + 1, 8);
  if (inClass && letter === "b") return [0x08, at + 1];
  const simple = SIMPLE_ESCAPES[letter];
  if (simple !== undefined) return [simple, at + 1];
  if (/^[\p{L}\p{N}]$/u.test(letter)) return undefined;
  return [letter.codePointAt(0) as number, at + 1];
}

function classItems(points: string[], start: number, ascii: boolean): [Item[], boolean, number] {
  let at = start;
  const negated = points[at] === "^";
  if (negated) at += 1;
  const items: Item[] = [];
  const pending: (Item | "-")[] = [];
  let first = true;
  for (;;) {
    const point = points[at];
    if (point === undefined) unsupported("an unterminated class");
    if (point === "]" && !first) {
      at += 1;
      break;
    }
    first = false;
    if (point === "\\") {
      const next = points[at + 1];
      if (next === undefined) unsupported("a trailing backslash");
      const set = classEscape(next, ascii);
      if (set !== undefined) {
        pending.push(set);
        at += 2;
        continue;
      }
      const code = escapedCode(points, at + 1, true);
      if (code === undefined) unsupported(`\\${next} in a class`);
      pending.push({ kind: "char", code: code[0] });
      at = code[1];
      continue;
    }
    if (point === "-" && pending.length > 0 && points[at + 1] !== "]" && pending[pending.length - 1] !== "-") {
      pending.push("-");
      at += 1;
      continue;
    }
    if (point === "[" && points[at + 1] === ":") unsupported("a POSIX class");
    pending.push({ kind: "char", code: point.codePointAt(0) as number });
    at += 1;
  }
  for (let index = 0; index < pending.length; index += 1) {
    const item = pending[index] as Item | "-";
    if (item === "-") unsupported("a dangling range");
    if (pending[index + 1] === "-") {
      const end = pending[index + 2];
      if (item.kind !== "char" || end === undefined || end === "-" || end.kind !== "char") unsupported("a bad character range");
      if (end.code < item.code) unsupported("a reversed character range");
      items.push({ kind: "set", body: `${literal(item.code)}-${literal(end.code)}` });
      index += 2;
      continue;
    }
    items.push(item);
  }
  return [items, negated, at];
}

function emitClass(items: Item[], negated: boolean): string {
  const positive = items
    .filter((item) => item.kind !== "negset")
    .map((item) => (item.kind === "char" ? literal(item.code) : (item as { body: string }).body))
    .join("");
  const negatives = items.filter((item): item is { kind: "negset"; body: string } => item.kind === "negset");
  if (negatives.length === 0) return negated ? `[^${positive}]` : `[${positive}]`;
  if (negated) unsupported("a negated class holding a negated escape");
  const parts = negatives.map((item) => `[^${item.body}]`);
  if (positive !== "") parts.unshift(`[${positive}]`);
  return `(?:${parts.join("|")})`;
}

export function translatePattern(pattern: string, ascii: boolean): string {
  const points = codePoints(pattern);
  const out: string[] = [];
  let at = 0;
  while (at < points.length) {
    const point = points[at] as string;
    if (point === "\\") {
      const next = points[at + 1];
      if (next === undefined) unsupported("a trailing backslash");
      const set = classEscape(next, ascii);
      if (set !== undefined) {
        out.push(emitClass([set], false));
        at += 2;
        continue;
      }
      if (next === "A") {
        out.push("^");
        at += 2;
        continue;
      }
      if (next === "Z") {
        out.push("$");
        at += 2;
        continue;
      }
      if (next === "b" || next === "B") {
        if (!ascii) unsupported("a Unicode word boundary");
        out.push(`\\${next}`);
        at += 2;
        continue;
      }
      if (/^[1-9]$/u.test(next)) unsupported("a back reference");
      const code = escapedCode(points, at + 1, false);
      if (code === undefined) unsupported(`\\${next}`);
      out.push(literal(code[0]));
      at = code[1];
      continue;
    }
    if (point === "[") {
      const [items, negated, end] = classItems(points, at + 1, ascii);
      out.push(emitClass(items, negated));
      at = end;
      continue;
    }
    if (point === "(") {
      if (points[at + 1] === "?") {
        const opener = GROUP_OPENERS.find((candidate) => points.slice(at, at + candidate.length).join("") === candidate);
        if (opener === undefined) unsupported("a group extension");
        out.push(opener);
        at += opener.length;
        continue;
      }
      out.push("(");
      at += 1;
      continue;
    }
    if (point === ".") {
      out.push("[^\\n]");
      at += 1;
      continue;
    }
    if (point === "{") {
      const rest = points.slice(at, at + 32).join("");
      const quantifier = QUANTIFIER.exec(rest);
      if (quantifier !== null && (quantifier[1] !== "" || quantifier[2] !== undefined)) {
        const low = quantifier[1] === "" ? "0" : quantifier[1];
        out.push(quantifier[2] === undefined ? `{${low}}` : `{${low},${quantifier[3]}}`);
        at += codePoints(quantifier[0]).length;
        continue;
      }
      out.push(literal(0x7b));
      at += 1;
      continue;
    }
    if (point === "}" || point === "]") {
      out.push(literal(point.codePointAt(0) as number));
      at += 1;
      continue;
    }
    out.push(point);
    at += 1;
  }
  return out.join("");
}

const COMPILED = new Map<string, RegExp>();

function compilePattern(pattern: string, ascii: boolean): RegExp {
  const key = `${ascii ? "a" : "u"}:${pattern}`;
  const known = COMPILED.get(key);
  if (known !== undefined) return known;
  let compiled: RegExp;
  try {
    compiled = new RegExp(translatePattern(pattern, ascii), "u");
  } catch (error) {
    if (error instanceof PatternError) throw error;
    throw new PatternError("schema pattern isn't a valid regular expression");
  }
  COMPILED.set(key, compiled);
  return compiled;
}

export function searchPattern(pattern: string, ascii: boolean, text: string): boolean {
  return compilePattern(pattern, ascii).test(text);
}

const UNICODE_WORD_SET = "\\p{L}\\p{N}_";
const UNICODE_WORD = `[${UNICODE_WORD_SET}]`;
const BOUNDARY = `(?:(?<=${UNICODE_WORD})(?!${UNICODE_WORD})|(?<!${UNICODE_WORD})(?=${UNICODE_WORD}))`;
const REGEX_SYNTAX = new Set([..."^$\\.*+?()[]{}|/"]);
const CLASS_REGEX_SYNTAX = new Set([..."^$\\.*+?()[]{}|/-"]);

function escapeOutside(ch: string, inClass: boolean): string | undefined {
  switch (ch) {
    case "d":
      return "\\p{Nd}";
    case "D":
      return inClass ? undefined : "\\P{Nd}";
    case "s":
      return inClass ? SPACE_CLASS : `[${SPACE_CLASS}]`;
    case "S":
      return inClass ? undefined : `[^${SPACE_CLASS}]`;
    case "w":
      return inClass ? UNICODE_WORD_SET : UNICODE_WORD;
    case "W":
      return inClass ? undefined : `[^${UNICODE_WORD_SET}]`;
    case "b":
      return inClass ? "\\x08" : BOUNDARY;
    case "Z":
      return inClass ? undefined : "$";
    default:
      return undefined;
  }
}

export function unicodeRegex(pattern: string, flags = ""): RegExp {
  let source = pattern;
  let extra = "";
  const inline = /^\(\?([a-z]+)\)/.exec(source);
  if (inline !== null) {
    if (inline[1]?.includes("i")) extra += "i";
    source = source.slice(inline[0].length);
  }
  let out = "";
  let inClass = false;
  for (let at = 0; at < source.length; at += 1) {
    const ch = source[at] as string;
    if (ch === "\\") {
      const next = source[at + 1] ?? "";
      at += 1;
      if (inClass && next === "S" && out.endsWith(SPACE_CLASS)) {
        out = `${out.slice(0, -SPACE_CLASS.length)}\\s\\S`;
        continue;
      }
      const mapped = escapeOutside(next, inClass);
      if (mapped !== undefined) out += mapped;
      else if (/[A-Za-z0-9]/.test(next)) {
        if (["D", "S", "W", "Z"].includes(next)) throw new Error(`unicodeRegex: \\${next} inside a class isn't supported`);
        out += `\\${next}`;
      } else if ((inClass ? CLASS_REGEX_SYNTAX : REGEX_SYNTAX).has(next)) out += `\\${next}`;
      else out += next;
      continue;
    }
    if (ch === "[" && !inClass) {
      inClass = true;
      out += ch;
      if (source[at + 1] === "^") {
        out += "^";
        at += 1;
      }
      if (source[at + 1] === "]") {
        out += "\\]";
        at += 1;
      }
      continue;
    }
    if (ch === "]" && inClass) inClass = false;
    else if (inClass && (ch === "[" || ch === "/" || ch === "{" || ch === "}" || ch === "(" || ch === ")" || ch === "|")) {
      out += `\\${ch}`;
      continue;
    }
    out += ch;
  }
  return new RegExp(out, `u${extra}${flags}`);
}

type DigitMatch = { groups: (string | undefined)[]; digits: (string | undefined)[] };

export class DigitPattern {
  private readonly pattern: RegExp;

  constructor(source: string, flags = "") {
    this.pattern = new RegExp(`^(?:${source.replaceAll("\\s", `[${SPACE_CLASS}]`)})$`, `${flags}d`);
  }

  fullmatch(text: string): DigitMatch | undefined {
    const points = codePoints(text);
    let mapped = "";
    let digits = "";
    for (const point of points) {
      const code = point.codePointAt(0) as number;
      const value = code < 0x80 ? -1 : decimalValue(code);
      if (value >= 0) {
        mapped += String.fromCharCode(0x30 + value);
        digits += String.fromCharCode(0x30 + value);
      } else {
        const unit = point.length === 1 ? point : "\ue000";
        mapped += unit;
        digits += unit;
      }
    }
    const match = this.pattern.exec(mapped);
    if (match === null || match.indices === undefined) return undefined;
    const groups: (string | undefined)[] = [];
    const ascii: (string | undefined)[] = [];
    for (let index = 1; index < match.length; index += 1) {
      const span = match.indices[index];
      groups.push(span === undefined ? undefined : points.slice(span[0], span[1]).join(""));
      ascii.push(span === undefined ? undefined : digits.slice(span[0], span[1]));
    }
    return { groups, digits: ascii };
  }
}
