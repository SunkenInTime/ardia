import fs from "node:fs";
import { constants } from "node:os";
import { win32 } from "node:path";
import { errnoOf, strerror, WINDOWS, windowsName } from "../paths.ts";
import { reprText } from "./repr.ts";

const ERRNO = constants.errno as Record<string, number>;
export const ENOENT = ERRNO["ENOENT"] as number;
export const EEXIST = ERRNO["EEXIST"] as number;
export const ENOTDIR = ERRNO["ENOTDIR"] as number;

export const effects = { done: false };

export class OsError extends Error {
  constructor(
    readonly errno: number | undefined,
    readonly strerror: string | undefined,
    readonly filename?: string,
    readonly filename2?: string,
    readonly bare?: string,
  ) {
    super(strerror ?? bare ?? "");
  }

  get notFound(): boolean {
    return this.errno === ENOENT;
  }

  get exists(): boolean {
    return this.errno === EEXIST;
  }

  text(): string {
    if (this.errno === undefined) return this.bare ?? "";
    let out = `[Errno ${this.errno}] ${this.strerror}`;
    if (this.filename !== undefined) out += `: ${reprText(this.filename)}`;
    if (this.filename2 !== undefined) out += ` -> ${reprText(this.filename2)}`;
    return out;
  }
}

export function fromErrno(errno: number, filename?: string, filename2?: string): OsError {
  let text: string;
  try {
    text = strerror(errno);
  } catch {
    text = `errno ${errno}`;
  }
  return new OsError(errno, text, filename, filename2);
}

export function osError(error: unknown, filename?: string, filename2?: string): unknown {
  if (error instanceof OsError) return error;
  const errno = errnoOf(error);
  if (errno === 0 || typeof (error as { code?: unknown }).code !== "string") return error;
  return fromErrno(errno, filename, filename2);
}

export function withOsError<T>(run: () => T, filename?: string, filename2?: string): T {
  try {
    return run();
  } catch (error) {
    throw osError(error, filename, filename2);
  }
}

export function lexists(path: string): boolean {
  try {
    fs.lstatSync(path);
    return true;
  } catch {
    return false;
  }
}

function statOrNull(path: string, follow: boolean): fs.Stats | null {
  try {
    return follow ? fs.statSync(path) : fs.lstatSync(path);
  } catch {
    return null;
  }
}

export function exists(path: string): boolean {
  return statOrNull(path, true) !== null;
}

export function isFile(path: string): boolean {
  return statOrNull(path, true)?.isFile() ?? false;
}

export function isDir(path: string): boolean {
  return statOrNull(path, true)?.isDirectory() ?? false;
}

export function isSymlink(path: string): boolean {
  return statOrNull(path, false)?.isSymbolicLink() ?? false;
}

export function parentOf(path: string): string {
  if (WINDOWS) return win32.dirname(path);
  const trimmed = path.length > 1 ? path.replace(/\/+$/u, "") : path;
  const slash = trimmed.lastIndexOf("/");
  if (slash < 0) return ".";
  if (slash === 0) return "/";
  return trimmed.slice(0, slash);
}

export function nameOf(path: string): string {
  if (WINDOWS) return windowsName(path);
  const parts = path.split("/").filter((part) => part !== "" && part !== ".");
  return parts.at(-1) ?? "";
}

export function mkdirs(path: string, parents: boolean, existOk: boolean): void {
  try {
    fs.mkdirSync(path, { mode: 0o777 });
    effects.done = true;
  } catch (error) {
    const wrapped = osError(error, path);
    if (parents && wrapped instanceof OsError && wrapped.notFound && parentOf(path) !== path) {
      mkdirs(parentOf(path), true, true);
      mkdirs(path, false, existOk);
      return;
    }
    if (!existOk || !isDir(path)) throw wrapped;
  }
}

export function umaskDefault(): number {
  const mask = process.umask(0);
  process.umask(mask);
  return 0o666 & ~mask;
}

const SIGNAL_NAMES = new Map<number, string>(Object.entries(constants.signals).map(([name, value]) => [value, name]));

export function osErrorText(error: unknown): string {
  const errno = errnoOf(error);
  if (errno === 0) return error instanceof Error ? error.message : String(error);
  const details = error as { path?: unknown; dest?: unknown };
  const head = `[Errno ${errno}] ${strerror(errno)}`;
  if (typeof details.path !== "string") return head;
  if (typeof details.dest === "string") return `${head}: ${reprText(details.path)} -> ${reprText(details.dest)}`;
  return `${head}: ${reprText(details.path)}`;
}

export function strerrorOr(error: unknown): string {
  const errno = errnoOf(error);
  return errno === 0 ? osErrorText(error) : strerror(errno);
}

function argvRepr(argv: readonly string[]): string {
  return `[${argv.map(reprText).join(", ")}]`;
}

export function calledProcessText(argv: readonly string[], code: number): string {
  if (code < 0) {
    const name = SIGNAL_NAMES.get(-code);
    return `Command '${argvRepr(argv)}' died with ${name === undefined ? `unknown signal ${-code}` : `<Signals.${name}: ${-code}>`}.`;
  }
  return `Command '${argvRepr(argv)}' returned non-zero exit status ${code}.`;
}

export function timeoutText(argv: readonly string[], seconds: number): string {
  return `Command '${argvRepr(argv)}' timed out after ${seconds} seconds`;
}

export function spawnErrorText(argv: readonly string[], errno: number): string {
  return `[Errno ${errno}] ${strerror(errno)}: ${reprText(argv[0] ?? "")}`;
}
