import { mayRetry, noteReadRetry } from "../act/retry.ts";
import { Ctx, wantsShow } from "../commands/ctx.ts";
import { asksHelp, dispatch } from "../commands/index.ts";
import { parse } from "../commands/parse.ts";
import { BrowseError, commandFailure, ConnectionLost, StaleRef, SUPERSEDED } from "../daemon-errors.ts";
import type { Options, Result } from "../daemon/render.ts";
import { currentFront, withFront } from "../state/front.ts";
import type { Ref } from "../state/refs.ts";
import { withTarget } from "../state/state.ts";
import { canonical } from "./command.ts";
import { followsRedrawnRefs, MAX_HEALS, rebound, refuseRedrawnAction } from "./heal.ts";

export type Ran = [Result, null] | [null, BrowseError];

export type Healed = { result: Result | null; error: BrowseError | null; command: string[]; heals: string[] };

export type HealPlan = {
  options?: Options;
  stdin?: string | null;
  target?: string | null;
  reloaded?: (error: StaleRef, name: string) => Promise<Ref | null>;
  onHeal?: (note: string, afterReload: boolean) => void;
  onReloadMissed?: () => void;
};

async function nestedScriptSource(ctx: Ctx, args: string[]): Promise<string> {
  const { SCRIPT_ALIASES, SCRIPT_FLAGS } = await import("../script/script.ts");
  const [options, positionals] = parse(args, SCRIPT_FLAGS, SCRIPT_ALIASES);
  const given = options["eval"] !== undefined || options["file"] !== undefined || positionals.some((word) => word !== "-");
  if (!given) return "";
  return (await import("../local.ts")).scriptSource(args, ctx.cwd, (file: string) => ctx.path(file));
}

async function inTurn<T>(ctx: Ctx, work: () => Promise<T>): Promise<T> {
  const running = currentFront();
  if (running !== null) return withFront(running, work);
  if (!wantsShow(ctx, {})) return work();
  const front = (await import("../commands/core.ts")).frontFor(ctx);
  try {
    return await withFront(front, work);
  } finally {
    front.close();
  }
}

export async function runCommand(ctx: Ctx, name: string, words: string[], ready: () => Promise<void> = async () => {}): Promise<Ran> {
  try {
    await ready();
  } catch (error) {
    if (error instanceof BrowseError) return [null, error];
    throw error;
  }
  try {
    return [await inTurn(ctx, () => dispatch(ctx, name, words)), null];
  } catch (error) {
    const failure = commandFailure(error);
    if (failure) return [null, failure];
    throw error;
  }
}

export function settledError(error: BrowseError, browser: { readonly alive: boolean; readonly closedByUs: boolean } | null): { error: BrowseError; lost: boolean } {
  if (error instanceof ConnectionLost) return { error, lost: true };
  if (browser === null || browser.alive || browser.closedByUs) return { error, lost: false };
  if (error.cause instanceof ConnectionLost) return { error, lost: true };
  return { error: new ConnectionLost(), lost: true };
}

export async function runStep(ctx: Ctx, argv: readonly string[], options: Options = {}, stdin: string | null = ctx.stdin): Promise<Ran> {
  if (argv.length === 0) return [null, new BrowseError("No command given")];
  const given = canonical(argv[0] as string);
  const repl = given === "repl";
  const name = repl ? "script" : given;
  const words = argv.slice(1);
  const helping = asksHelp(name, words);
  let source: string | null;
  try {
    source = name === "script" && !helping ? await nestedScriptSource(ctx, words) : stdin;
  } catch (error) {
    const failure = commandFailure(error);
    if (failure) return [null, failure];
    throw error;
  }
  const sub = new Ctx(ctx.state, { ...ctx.options, ...options }, ctx.cwd, ctx.env, source, name);
  sub.boundTarget = ctx.boundTarget;
  return runCommand(sub, name, repl && !helping ? ["--repl", ...words] : words);
}

function successorCommand(command: readonly string[], error: StaleRef): string[] | null {
  if (error.successor === null || error.successor === error.staleRef) return null;
  return rebound(command, error.staleRef, error.successor);
}

export async function runHealed(ctx: Ctx, argv: readonly string[], plan: HealPlan = {}): Promise<Healed> {
  let command = [...argv];
  const heals: string[] = [];
  const name = command.length > 0 ? canonical(command[0] as string) : "";
  const target = plan.target ?? null;
  const willHeal = (error: StaleRef): boolean => followsRedrawnRefs(command) && heals.length < MAX_HEALS && successorCommand(command, error) !== null;
  const scope = new Ctx(ctx.state, ctx.options, ctx.cwd, ctx.env, ctx.stdin, ctx.command);
  scope.boundTarget = target ?? ctx.boundTarget;
  const attempt = (): Promise<Ran> => withTarget(target, () => runStep(scope, command, { ...plan.options, will_heal_stale_ref: willHeal }, plan.stdin));
  let [result, error] = await attempt();
  if (error !== null && mayRetry(name, error)) {
    noteReadRetry();
    [result, error] = await attempt();
  }
  refuseRedrawnAction(command, error);
  while (error instanceof StaleRef && heals.length < MAX_HEALS) {
    const swapped = successorCommand(command, error);
    if (swapped === null) break;
    const note = `↻ @${error.staleRef}→@${error.successor}`;
    heals.push(note);
    command = swapped;
    plan.onHeal?.(note, false);
    [result, error] = await attempt();
    refuseRedrawnAction(command, error);
  }
  if (plan.reloaded && error instanceof StaleRef && error.code === SUPERSEDED && heals.length < MAX_HEALS) {
    let fresh: Ref | null = null;
    try {
      fresh = await plan.reloaded(error, name);
    } catch (caught) {
      if (!(caught instanceof ConnectionLost)) throw caught;
      error = caught;
    }
    if (error instanceof StaleRef) {
      const swapped = fresh === null ? null : rebound(command, error.staleRef, fresh.id);
      if (fresh !== null && swapped !== null) {
        const note = `↻ @${error.staleRef}→@${fresh.id} (the page reloaded; same ${fresh.role} "${fresh.name}" on the same site)`;
        heals.push(note);
        command = swapped;
        plan.onHeal?.(note, true);
        [result, error] = await attempt();
      } else plan.onReloadMissed?.();
    }
  }
  return { result, error, command, heals };
}
