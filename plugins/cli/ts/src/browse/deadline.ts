import type { Value } from "../json.ts";
import { pythonFloat } from "./args.ts";
import { builtinCrash, type PythonCrash } from "./errors.ts";
import { BEHIND_SCRIPT_WAIT, CLIENT_RULES, commandLimit, LIMIT_MARGIN, QUEUE_WAIT, queueWait } from "./limits.ts";
import { reprText } from "../util/repr.ts";

const PYTIME_LIMIT = 2 ** 63;

function timeoutOf(value: Value): number | PythonCrash {
  if (typeof value === "bigint") return Number(value) / 1000;
  const text = String(value);
  const parsed = pythonFloat(text);
  if (parsed === undefined) return builtinCrash("ValueError", `could not convert string to float: ${reprText(text)}`);
  return parsed / 1000;
}

export function answerDeadline(argv: readonly string[], timeoutMs: Value, patient = false): number | PythonCrash {
  const timeout = timeoutOf(timeoutMs);
  if (typeof timeout !== "number") return timeout;
  const name = argv[0] ?? "";
  const rest = argv.slice(1);
  const waits = Math.max(queueWait(name, rest, QUEUE_WAIT, patient, CLIENT_RULES), BEHIND_SCRIPT_WAIT);
  const seconds = waits + commandLimit(name, rest, timeout, CLIENT_RULES) + LIMIT_MARGIN;
  if (Number.isNaN(seconds)) return builtinCrash("ValueError", "Invalid value NaN (not a number)");
  if (Math.ceil(seconds * 1e9) >= PYTIME_LIMIT) return builtinCrash("OverflowError", "timestamp out of range for C PyTime_t");
  return seconds;
}
