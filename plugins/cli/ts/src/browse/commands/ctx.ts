import fs from "node:fs";
import path from "node:path";
import { DEFAULT_TIMEOUT_MS } from "../limits.ts";
import type { Options, Result } from "../daemon/render.ts";
import type { State } from "../state/state.ts";

const WINDOWS = process.platform === "win32";
const SEPARATORS = WINDOWS ? /[\\/]/u : /\//u;

export function expandUser(value: string): string {
  if (!value.startsWith("~")) return value;
  const cut = value.search(SEPARATORS);
  const user = cut < 0 ? value.slice(1) : value.slice(1, cut);
  if (user !== "") return value;
  const home = WINDOWS ? process.env["HOME"] || process.env["USERPROFILE"] : process.env["HOME"];
  if (home === undefined) return value;
  if (cut < 0) return home || path.sep;
  return home.replace(WINDOWS ? /[\\/]+$/u : /\/+$/u, "") + value.slice(cut);
}

function driveOf(cwd: string): string | undefined {
  return /^(?:\\\\[?.]\\)?([a-z]:)/iu.exec(cwd)?.[1]?.toLowerCase();
}

function pathStart(filename: string, cwd: string): [string, string[]] {
  const { root } = path.parse(filename);
  const sameDrive = WINDOWS && /^[a-z]:$/iu.test(root) && driveOf(cwd) === root.toLowerCase();
  const current = !root || sameDrive ? cwd : WINDOWS ? path.resolve(cwd, root) : root;
  return [current, filename.slice(root.length).split(SEPARATORS).reverse()];
}

function appendRaw(base: string, tail: string): string {
  if (!tail) return base;
  return (WINDOWS ? /[\\/]$/u : /\/$/u).test(base) ? base + tail : base + path.sep + tail;
}

function absoluteCwd(cwd: string): string {
  const cwdRoot = path.parse(cwd).root;
  if (path.isAbsolute(cwd)) {
    return WINDOWS && cwdRoot.length === 1 ? appendRaw(path.resolve(cwdRoot), cwd.slice(1)) : cwd;
  }
  if (WINDOWS && cwdRoot.length === 2 && /^[a-z]:$/iu.test(cwdRoot)) {
    const here = process.cwd();
    return appendRaw(here.slice(0, 2).toLowerCase() === cwdRoot.toLowerCase() ? here : path.resolve(cwdRoot), cwd.slice(2));
  }
  return appendRaw(process.cwd(), cwd);
}

export function pyResolve(filename: string, cwd = process.cwd()): string {
  const absolute = absoluteCwd(cwd);
  const [base, parts] = pathStart(filename, absolute);
  const { root } = path.parse(base);
  const rest: (string | null)[] = [...parts, ...base.slice(root.length).split(SEPARATORS).reverse()];
  let partCount = rest.length;
  let current = root;
  const seen = new Map<string, string | null>();
  while (partCount) {
    const name = rest.pop();
    if (name === null) {
      seen.set(rest.pop() as string, current);
      continue;
    }
    partCount -= 1;
    if (!name || name === ".") continue;
    if (name === "..") {
      current = path.dirname(current);
      continue;
    }
    const next = path.join(current, name);
    let target: string;
    try {
      if (!fs.lstatSync(next).isSymbolicLink()) {
        current = next;
        continue;
      }
      if (seen.has(next)) {
        const known = seen.get(next);
        current = known ?? next;
        continue;
      }
      target = fs.readlinkSync(next);
    } catch {
      current = next;
      continue;
    }
    const [base, parts] = pathStart(target, current);
    current = base;
    seen.set(next, null);
    rest.push(next, null);
    rest.push(...parts);
    partCount += parts.length;
  }
  return current;
}

export class Ctx {
  constructor(
    readonly state: State,
    readonly options: Options,
    readonly cwd: string,
    readonly env: Record<string, unknown>,
    readonly stdin: string | null,
    readonly command = "",
  ) {}

  boundTarget: string | null = null;

  get humanize(): boolean {
    return Boolean(this.options["humanize"]);
  }

  get timeout(): number {
    return Number(this.options["timeout_ms"] || DEFAULT_TIMEOUT_MS) / 1000;
  }

  appearWait(fallback: number): number {
    const given = this.options["step_timeout_ms"];
    return typeof given === "number" && Number.isFinite(given) && given > 0 ? given / 1000 : fallback;
  }

  path(value: string): string {
    return pyResolve(expandUser(value), this.cwd);
  }
}

export type Handler = (ctx: Ctx, argv: string[]) => Promise<Result>;

export function wantsShow(ctx: Ctx, options: Record<string, unknown>): boolean {
  return Boolean(options["show"] || ctx.options["show"] || ["1", "true", "yes", "on"].includes(String(ctx.env["AGENT_BROWSER_SHOW_TAB"] || "").toLowerCase()));
}
