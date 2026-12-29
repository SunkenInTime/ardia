import { crashValue } from "../crash.ts";
import { floatRepr } from "../json.ts";
import { TypedError } from "../util/exceptions.ts";
import { formatG, parseIntText } from "../util/numbers.ts";
import type { Crash } from "../crash.ts";
import { canonical } from "./engine/command.ts";

export class BrowseError extends Error {
  constructor(
    readonly text: string,
    readonly exit: number = 1,
    readonly code?: string,
    readonly fallback: string = "browse_error",
  ) {
    super(text);
  }
}

export class PythonCrash extends Error {
  constructor(
    readonly crash: Crash,
    readonly line: string,
  ) {
    super(line);
  }
}

export function builtinCrash(kind: string, message: string): PythonCrash {
  return new PythonCrash({ kind, value: crashValue(kind, message) }, `${kind}: ${message}`);
}

export function unreachable(message: string): BrowseError {
  return new BrowseError(message, 2, undefined, "daemon_unreachable");
}

export function outcomeUnknown(action: string, why: string): BrowseError {
  return new BrowseError(`${why}; the outcome of ${action} is unknown, so it wasn't retried`, 1, "outcome_unknown");
}

export const READ_ONLY_COMMANDS: ReadonlySet<string> = new Set(["get", "help", "is", "links", "query", "version"]);

function commandOf(command: string): { name: string; mutating: boolean } {
  const name = canonical(command);
  return { name, mutating: !READ_ONLY_COMMANDS.has(name) };
}

export function mutatingCommand(command: string): boolean {
  return commandOf(command).mutating;
}

export function gone(command: string): BrowseError {
  const { name, mutating } = commandOf(command);
  if (mutating) return outcomeUnknown(`\`${name}\``, "the ardia browse daemon went away after it took the command (see the session log)");
  return unreachable("the ardia browse daemon closed the connection without answering (it may have exited; see the session log)");
}

export function interruptedAfterSend(command: string): BrowseError | null {
  const { name, mutating } = commandOf(command);
  if (!mutating) return null;
  const error = outcomeUnknown(`\`${name}\``, "interrupted after the ardia browse daemon may have taken the command");
  return new BrowseError(error.text, 130, error.code, error.fallback);
}

export function cancelledAfterSend(command: string): BrowseError {
  const { name, mutating } = commandOf(command);
  if (mutating) return outcomeUnknown(`\`${name}\``, "the request was cancelled after the ardia browse daemon may have taken it");
  return new BrowseError("cancelled", 130, "interrupted");
}

export function stalled(command: string, seconds: number): BrowseError {
  const { name, mutating } = commandOf(command);
  const why = `the ardia browse daemon didn't answer in ${formatG(seconds)} s (see the session log)`;
  return mutating ? outcomeUnknown(`\`${name}\``, why) : new BrowseError(why, 2, undefined, "daemon_timeout");
}

export function namedError(type: string, message: string): Error {
  const error = new Error(message);
  error.name = type;
  return error;
}

export function intArg(text: string): number {
  try {
    return Number(parseIntText(text));
  } catch (error) {
    if (error instanceof TypedError) throw namedError(error.type, error.message);
    throw error;
  }
}

export function rawFloat(value: number): unknown {
  const raw = (JSON as unknown as { rawJSON?: (text: string) => unknown }).rawJSON;
  return raw && Number.isFinite(value) ? raw(floatRepr(value)) : value;
}
