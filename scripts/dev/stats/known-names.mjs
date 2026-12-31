import { readFileSync } from "node:fs";
import { parseSchema } from "../../../tools/checks/telemetry-schema-check.mjs";

const read = (name) => readFileSync(new URL(`../../../crates/telemetry/${name}`, import.meta.url), "utf8");
const meanings = Object.assign({}, ...Object.values(JSON.parse(read("fields.json"))));

function fixedList(field) {
  const names = /: ([a-z_]+(?:, [a-z_]+)+);/.exec(meanings[field])?.[1];
  if (!names) throw new Error(`crates/telemetry/fields.json no longer lists the values of ${field}`);
  return names.split(", ");
}

const WINDOWS = ["main", "little", "settings", "onboarding"];
const ACTIVITIES = ["unattributed", "none", "command", "control_handler", "omnibox_query", ...WINDOWS.flatMap((w) => [`frame_${w}`, `window_open_${w}`])];
const causes = new Set([...fixedList("app_freeze.cause"), ...ACTIVITIES]);
const waits = new Set(["", ...fixedList("app_freeze.wait")]);

export const knownCause = (value) => (causes.has(value) ? value : "other");
export const knownWait = (value) => (waits.has(value) ? value : "other");
export const declaredFields = () => parseSchema(read("schema.toml"));
