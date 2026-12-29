import { Float, floatRepr, type JsonObject, type Value } from "../json.ts";
import { codePoints } from "./codepoints.ts";
import { isPrintableCode } from "./unicode.ts";

function hex(code: number, width: number): string {
  return code.toString(16).padStart(width, "0");
}

export function reprText(text: string): string {
  const quote = text.includes("'") && !text.includes('"') ? '"' : "'";
  let out = quote;
  for (const point of codePoints(text)) {
    const code = point.codePointAt(0) as number;
    if (point === quote || point === "\\") out += `\\${point}`;
    else if (point === "\t") out += "\\t";
    else if (point === "\n") out += "\\n";
    else if (point === "\r") out += "\\r";
    else if (code < 0x20 || code === 0x7f) out += `\\x${hex(code, 2)}`;
    else if (code < 0x7f || isPrintableCode(code)) out += point;
    else if (code <= 0xff) out += `\\x${hex(code, 2)}`;
    else if (code <= 0xffff) out += `\\u${hex(code, 4)}`;
    else out += `\\U${hex(code, 8)}`;
  }
  return out + quote;
}

type ReprFrame = { entries: [string | undefined, Value][]; next: number; close: string };

export function repr(value: Value): string {
  const out: string[] = [];
  const stack: ReprFrame[] = [];
  const emit = (child: Value) => {
    if (typeof child === "string") out.push(reprText(child));
    else if (!Array.isArray(child) && !(child instanceof Map)) out.push(strOf(child));
    else {
      const container = child as Value[] | JsonObject;
      const entries: [string | undefined, Value][] = Array.isArray(container) ? container.map((inner): [undefined, Value] => [undefined, inner]) : [...container];
      out.push(Array.isArray(container) ? "[" : "{");
      stack.push({ entries, next: 0, close: Array.isArray(container) ? "]" : "}" });
    }
  };
  emit(value);
  for (let frame = stack.at(-1); frame !== undefined; frame = stack.at(-1)) {
    if (frame.next === frame.entries.length) {
      stack.pop();
      out.push(frame.close);
      continue;
    }
    const [key, child] = frame.entries[frame.next] as [string | undefined, Value];
    if (frame.next > 0) out.push(", ");
    frame.next += 1;
    if (key !== undefined) out.push(`${reprText(key)}: `);
    emit(child);
  }
  return out.join("");
}

export function strOf(value: Value | undefined): string {
  if (value === undefined || value === null) return "None";
  if (value === true) return "True";
  if (value === false) return "False";
  if (typeof value === "bigint") return value.toString();
  if (value instanceof Float) return floatRepr(value.value);
  if (typeof value === "string") return value;
  return repr(value);
}
