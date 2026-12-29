import { floatRepr, parseText } from "../json.ts";
import { reprText, strOf } from "./repr.ts";

export function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

export function truthy(value: unknown): boolean {
  if (value === null || value === undefined || value === false || value === 0 || value === "") return false;
  if (Array.isArray(value)) return value.length > 0;
  if (isRecord(value)) {
    for (const key in value) if (Object.hasOwn(value, key)) return true;
    return false;
  }
  return true;
}

export function ownValue(value: unknown, key: string): unknown {
  return isRecord(value) && Object.hasOwn(value, key) ? value[key] : undefined;
}

export function equalsTrue(value: unknown): boolean {
  return value === true || value === 1;
}

export function equalsFalse(value: unknown): boolean {
  return value === false || value === 0;
}

function plainRepr(value: unknown): string {
  if (value === null || value === undefined) return "None";
  if (value === true) return "True";
  if (value === false) return "False";
  if (typeof value === "number") return Number.isInteger(value) && Math.abs(value) < 1e16 ? String(value) : floatRepr(value);
  if (typeof value === "string") return reprText(value);
  if (Array.isArray(value)) return `[${value.map(plainRepr).join(", ")}]`;
  if (isRecord(value)) return `{${Object.entries(value).map(([key, item]) => `${reprText(key)}: ${plainRepr(item)}`).join(", ")}}`;
  return String(value);
}

export function plainStr(value: unknown): string {
  return typeof value === "string" ? value : plainRepr(value);
}

export function jsonStr(value: unknown): string {
  if (value === undefined || value === null) return "None";
  if (value === true) return "True";
  if (value === false) return "False";
  if (typeof value === "string") return value;
  if (typeof value === "number") return Number.isInteger(value) ? BigInt(value).toString() : floatRepr(value);
  const parsed = parseText(JSON.stringify(value));
  return parsed === undefined ? String(value) : strOf(parsed);
}
