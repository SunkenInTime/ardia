import { dumps, Float, floatRepr, isWideInt, type JsonObject, type Value } from "../json.ts";
import { codePoints, compareText } from "./codepoints.ts";
import { CliError, PythonError, Unsupported } from "./exceptions.ts";
import { repr } from "./repr.ts";

type Num = bigint | Float;

export class Uncomparable extends Error {}

function typeName(value: Value | undefined): string {
  if (value === undefined || value === null) return "NoneType";
  if (typeof value === "boolean") return "bool";
  if (typeof value === "bigint") return "int";
  if (value instanceof Float) return "float";
  if (typeof value === "string") return "str";
  return Array.isArray(value) ? "list" : "dict";
}

export function isDict(value: Value | undefined): value is JsonObject {
  return value instanceof Map;
}

export function isList(value: Value | undefined): value is Value[] {
  return Array.isArray(value);
}

export function isStr(value: Value | undefined): value is string {
  return typeof value === "string";
}

export function isNumber(value: Value | undefined): value is Num {
  return typeof value === "bigint" || value instanceof Float;
}

export function isInt(value: Value | undefined): boolean {
  return typeof value === "bigint" || typeof value === "boolean";
}

export function isFiniteNumber(value: Num): boolean {
  return typeof value === "bigint" || Number.isFinite(value.value);
}

export function truthy(value: Value | undefined): boolean {
  if (value === undefined || value === null) return false;
  if (typeof value === "boolean") return value;
  if (typeof value === "bigint") return value !== 0n;
  if (value instanceof Float) return value.value !== 0;
  if (typeof value === "string" || Array.isArray(value)) return value.length > 0;
  return value.size > 0;
}

export function dict(value: Value | undefined): JsonObject {
  if (value instanceof Map) return value;
  throw new PythonError("AttributeError", `'${typeName(value)}' object has no attribute 'get'`);
}

export function getOrNull(value: Value | undefined, key: string): Value {
  return dict(value).get(key) ?? null;
}

export function get(value: Value | undefined, key: string): Value | undefined {
  return value instanceof Map ? value.get(key) : undefined;
}

export function getOr(record: JsonObject, key: string, fallback: Value): Value {
  return record.has(key) ? (record.get(key) as Value) : fallback;
}

export function iterate(value: Value | undefined): Value[] {
  if (Array.isArray(value)) return value;
  if (typeof value === "string") return codePoints(value);
  if (value instanceof Map) return [...value.keys()];
  throw new CliError(`expected a list, string, or object, got ${typeName(value)}`, 1, "invalid_value");
}

export function iterateOrEmpty(value: Value | undefined): Value[] {
  if (!truthy(value) || value === undefined) return [];
  if (Array.isArray(value) || typeof value === "string" || value instanceof Map) return iterate(value);
  throw new PythonError("TypeError", `'${typeName(value)}' object is not iterable`);
}

export function length(value: Value | undefined): number {
  if (Array.isArray(value)) return value.length;
  if (typeof value === "string") return codePoints(value).length;
  if (value instanceof Map) return value.size;
  throw new PythonError("TypeError", `object of type '${typeName(value)}' has no len()`);
}

const EXACT = 9_007_199_254_740_992;

export function number(value: Value | undefined): number {
  if (typeof value === "boolean") return value ? 1 : 0;
  if (typeof value === "bigint" && !isWideInt(value) && Math.abs(Number(value)) <= EXACT) return Number(value);
  if (value instanceof Float && Number.isFinite(value.value)) return value.value;
  throw new Unsupported();
}

export function equalsInt(value: Value | undefined, wanted: bigint): boolean {
  if (typeof value === "boolean") return BigInt(value ? 1 : 0) === wanted;
  if (typeof value === "bigint") return !isWideInt(value) && value === wanted;
  if (value instanceof Float) {
    const wantedAsFloat = Number(wanted);
    return Number.isInteger(value.value) && value.value >= 0 && value.value === wantedAsFloat && BigInt(wantedAsFloat) === wanted;
  }
  return false;
}

function numeric(value: Value | undefined): number | bigint | undefined {
  if (typeof value === "boolean") return value ? 1n : 0n;
  if (typeof value === "bigint") return value;
  if (value instanceof Float) return value.value;
  return undefined;
}

export function less(a: Num | boolean, b: Num | boolean): boolean {
  return (numeric(a) as number) < (numeric(b) as number);
}

export function lessOrEqual(a: Num | boolean, b: Num | boolean): boolean {
  return (numeric(a) as number) <= (numeric(b) as number);
}

export function numEqual(a: Num | boolean, b: Num | boolean): boolean {
  return (numeric(a) as number) == (numeric(b) as number);
}

export function valuesEqual(left: Value | undefined, right: Value | undefined): boolean {
  if (left === undefined || right === undefined) return left === right;
  const a = numeric(left);
  const b = numeric(right);
  if (a !== undefined || b !== undefined) return a !== undefined && b !== undefined && (a as number) == (b as number);
  if (Array.isArray(left)) return Array.isArray(right) && left.length === right.length && left.every((item, index) => valuesEqual(item, right[index]));
  if (left instanceof Map) {
    if (!(right instanceof Map) || left.size !== right.size) return false;
    for (const [key, item] of left) if (!right.has(key) || !valuesEqual(item, right.get(key))) return false;
    return true;
  }
  return left === right;
}

function compareNumbers(left: number | bigint, right: number | bigint): number {
  if (typeof left === "bigint" && typeof right === "bigint") return left < right ? -1 : left > right ? 1 : 0;
  const a = Number(left);
  const b = Number(right);
  if (Number.isNaN(a) || Number.isNaN(b)) return 0;
  return a < b ? -1 : a > b ? 1 : 0;
}

export function compareValues(left: Value, right: Value): number {
  const a = numeric(left);
  const b = numeric(right);
  if (a !== undefined && b !== undefined) return compareNumbers(a, b);
  if (typeof left === "string" && typeof right === "string") return compareText(left, right);
  if (Array.isArray(left) && Array.isArray(right)) {
    for (let index = 0; index < Math.min(left.length, right.length); index += 1) {
      if (!valuesEqual(left[index], right[index])) return compareValues(left[index] as Value, right[index] as Value);
    }
    return left.length - right.length;
  }
  throw new Uncomparable();
}

export function show(value: Value): string {
  return typeof value === "string" ? value : dumps(value, "spaced");
}

export function scalarText(value: Value): string {
  if (value === null) return "None";
  if (value === true) return "True";
  if (value === false) return "False";
  if (typeof value === "bigint" || typeof value === "string") return String(value);
  if (value instanceof Float) return floatRepr(value.value);
  return repr(value);
}

export function deepCopy(value: Value): Value {
  if (Array.isArray(value)) return value.map(deepCopy);
  if (value instanceof Map) return new Map([...value].map(([key, item]) => [key, deepCopy(item)]));
  return value;
}
