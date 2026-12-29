import { dumps } from "../../json.ts";
import { pyValue, Result } from "../daemon/render.ts";
import { BrowseError, Gated, Usage } from "../daemon-errors.ts";
import { buildParams, encodedSize, MAX_CDP_PARAMS, ParamsError, wireParams } from "../cdp/params.ts";
import * as raw from "../cdp/raw.ts";
import { parseTimeout } from "../script/timeout.ts";
import type { Page } from "../state/page.ts";
import type { State } from "../state/state.ts";
import { borrowedTab } from "./borrowed.ts";
import type { Ctx } from "./ctx.ts";
import { register } from "./index.ts";

export { CDP_FLAGS, CDP_METHOD, CDP_SUBCOMMAND_FLAGS, CDP_SUBCOMMAND_USAGE, CDP_SUBCOMMANDS, CDP_USAGE, type CdpSubcommand, cdpSubcommand } from "./cdp-args.ts";
import { CDP_FLAGS, CDP_METHOD, CDP_SUBCOMMAND_FLAGS, CDP_SUBCOMMAND_USAGE, CDP_SUBCOMMANDS, CDP_USAGE, type CdpSubcommand, cdpSubcommand, missingOperand } from "./cdp-args.ts";
import { need, parse } from "./parse.ts";
import { noteRawThrottle } from "../changes/throttle.ts";
import { trimSpace } from "../../util/space.ts";

const WAIT_TIMEOUT = 10;

export type CdpParsed = { sub: CdpSubcommand; options: Record<string, unknown>; args: string[] };

export function parseCdp(argv: readonly string[]): CdpParsed {
  const sub = cdpSubcommand(argv);
  const bare = missingOperand(argv);
  if (bare !== null) throw new Usage(`${bare} needs a value`);
  const flags = CDP_SUBCOMMAND_FLAGS[sub];
  const [options, positionals] = parse(argv, CDP_FLAGS);
  for (const name of Object.keys(CDP_FLAGS)) {
    const key = name.slice(2).replaceAll("-", "_");
    if (options[key] !== undefined && flags[name] === undefined) {
      const owner = CDP_SUBCOMMANDS.find((other) => CDP_SUBCOMMAND_FLAGS[other][name] !== undefined && other !== sub);
      const label = sub === "call" ? "cdp <Domain.method>" : `cdp ${sub}`;
      throw new Usage(`${label} doesn't take ${name}${owner === undefined ? "" : `; it goes with cdp ${owner}`}`);
    }
  }
  if (sub !== "call") return { sub, options, args: positionals.slice(1) };
  if (positionals.length !== 2 || !trimSpace(positionals[1] as string).startsWith("{")) return { sub, options, args: positionals };
  if (options["params"] !== undefined) throw new Usage("give the params once: as a JSON object after the method or with --params, not both");
  return { sub, options: { ...options, params: positionals[1] }, args: positionals.slice(0, 1) };
}

export function cdpTarget(options: Record<string, unknown>): string | null {
  const target = options["target"];
  if (target === undefined || target === null) return null;
  if (trimSpace(String(target)) === "") {
    throw new Usage("cdp --target is empty; name a tab (like t2) or browser, or leave --target out for this session's tab");
  }
  return String(target);
}

export function cdpSessionId(options: Record<string, unknown>): string | null {
  const session = options["cdp_session"];
  if (session === undefined || session === null) return null;
  const given = trimSpace(String(session));
  if (given === "" || !/^[A-Za-z0-9._:-]{1,128}$/u.test(given)) {
    throw new Usage("cdp --cdp-session takes the sessionId of a DevTools session cdp attached, as `cdp session` lists them");
  }
  return given;
}

function wholeNumber(value: unknown, name: string, low: number, high: number): number | null {
  if (value === undefined || value === null) return null;
  const text = trimSpace(String(value));
  if (!/^[0-9]{1,9}$/u.test(text)) throw new Usage(`${name} takes a whole number, not ${String(value)}`);
  const number = Number(text);
  if (number < low || number > high) throw new Usage(`${name} takes a number from ${low} to ${high}, not ${text}`);
  return number;
}

export function cdpParams(given: string | null | undefined, pairs: readonly string[], stdin: string | null): ReturnType<typeof buildParams> & object {
  let params;
  try {
    params = buildParams(given, pairs, stdin ?? "") ?? new Map();
  } catch (error) {
    if (error instanceof ParamsError) throw new Usage(error.message.replaceAll("-p ", "--param "));
    throw error;
  }
  if (encodedSize(params) > MAX_CDP_PARAMS) throw new Usage("--params is over 1 MB once encoded");
  return params;
}

export function checkCdpArgs(argv: readonly string[]): CdpParsed {
  const parsed = parseCdp(argv);
  cdpTarget(parsed.options);
  cdpSessionId(parsed.options);
  if (parsed.options["timeout"] !== undefined && parsed.options["timeout"] !== null) parseTimeout(parsed.options["timeout"] as string);
  wholeNumber(parsed.options["limit"], "cdp events --limit", 1, raw.EVENT_LIMIT);
  wholeNumber(parsed.options["since"], `cdp ${parsed.sub} --since`, 0, Number.MAX_SAFE_INTEGER);
  if (parsed.sub === "events" && parsed.options["match"] !== undefined) eventPattern(String(parsed.options["match"]));
  if (parsed.sub === "wait") {
    need(parsed.args, 1, CDP_SUBCOMMAND_USAGE.wait);
    if (parsed.args.length > 1) throw new Usage(`Usage: ardia browse ${CDP_SUBCOMMAND_USAGE.wait}`);
    eventPattern(parsed.args[0] as string);
  } else if (parsed.sub !== "call" && parsed.args.length > 0) {
    throw new Usage(`Usage: ardia browse ${CDP_SUBCOMMAND_USAGE[parsed.sub]}`);
  }
  return parsed;
}

function eventPattern(pattern: string): string {
  if (pattern === "") throw new Usage("The event pattern is empty; give Domain.event, Domain.* or Domain, * for every event, or leave --match out");
  try {
    raw.eventMatcher(pattern);
  } catch (error) {
    if (error instanceof BrowseError) throw new Usage(error.text);
    throw error;
  }
  return pattern;
}

function refuseRawOnBorrowed(ctx: Ctx, page: Page, method: string): void {
  const borrowed = borrowedTab(ctx.state);
  if (borrowed && borrowed === page.targetId) {
    const tab = ctx.state.tabId(borrowed);
    throw new BrowseError(
      `This session is using your tab [${tab}] (picked with \`tab active\`), so it won't send raw DevTools calls to it ` +
        `unless you name it. To send this one there anyway: \`ardia browse cdp ${method} --target ${tab}\`; to browse on ` +
        `your own, use \`ardia browse open <url>\`${ctx.state.scriptsRunning > 0 ? `; in a script: page.cdp(method, params, { target: "${tab}" }), or a handle from attachActiveTab()` : ""}`,
      { tabId: tab },
      "borrowed_tab",
    );
  }
}

export function liveWhile(state: State, targetId: string): () => boolean {
  const session = raw.rawSessionOf(state, targetId);
  const browser = state.browser;
  return () => session !== null && browser !== null && state.browser === browser && browser.alive && raw.rawSessionOf(state, targetId) === session;
}

type Where = { key: string; label: string };

async function explicitTarget(ctx: Ctx, target: string | null): Promise<Where | null> {
  const state = ctx.state;
  if (target === raw.BROWSER) {
    await state.connect();
    return { key: raw.BROWSER, label: raw.BROWSER };
  }
  if (target !== null || ctx.boundTarget !== null) {
    await state.connect();
    await state.refreshTargets();
    const targetId = target !== null ? await state.findTab(target) : (ctx.boundTarget as string);
    return { key: targetId, label: state.tabId(targetId) };
  }
  return null;
}

async function knownTab(state: State, target: string): Promise<string> {
  try {
    return await state.findTab(target);
  } catch (error) {
    if (!(error instanceof BrowseError) || error instanceof Usage || error.code !== "tab_not_found") throw error;
  }
  await state.connect();
  await state.refreshTargets();
  return state.findTab(target);
}

async function listeningTarget(ctx: Ctx, target: string | null, sessionId: string | null = null): Promise<Where> {
  const state = ctx.state;
  if (target === raw.BROWSER) return { key: raw.BROWSER, label: raw.BROWSER };
  if (target !== null) {
    const targetId = await knownTab(state, target);
    return { key: targetId, label: state.tabId(targetId) };
  }
  if (sessionId !== null) {
    const owner = raw.sessionOwner(state, sessionId);
    if (owner === null) throw raw.unknownSession(sessionId);
    return { key: owner, label: labelOf(state, owner) };
  }
  if (ctx.boundTarget !== null) return { key: ctx.boundTarget, label: state.tabId(ctx.boundTarget) };
  const current = state.current;
  if (current !== null && state.targetInfos.has(current)) return { key: current, label: state.tabId(current) };
  const page = await state.page();
  return { key: page.targetId, label: state.tabId(page.targetId) };
}

function listened(answer: Result, where: Where): Result {
  answer.listenedOn = where.key;
  return answer;
}

function labelOf(state: State, key: string): string {
  return key === raw.BROWSER ? raw.BROWSER : state.tabId(key);
}

function callResult(method: string, where: string, session: string, sessionId: string | null, result: Record<string, unknown>): Result {
  const filled = Object.keys(result).length > 0;
  const answer = new Result({ method, target: where, session, sessionId, result }, filled ? dumps(pyValue(result), "indented") : `✓ ${method}`, true);
  answer.whole = true;
  return answer;
}

async function callMethod(ctx: Ctx, options: Record<string, unknown>, args: string[]): Promise<Result> {
  need(args, 1, CDP_USAGE);
  if (args.length > 1) throw new Usage(`Usage: ardia browse ${CDP_USAGE} (params go in --params or --param)`);
  const method = args[0] as string;
  if (!CDP_METHOD.test(method)) throw new Usage(`${method} isn't a DevTools method name; give Domain.method, like Page.getLayoutMetrics`);
  const params = wireParams(cdpParams(options["params"] as string | undefined, (options["param"] as string[] | undefined) ?? [], ctx.stdin));
  const timeout = options["timeout"] ? parseTimeout(options["timeout"] as string) : 30;
  const target = cdpTarget(options);
  const sessionId = cdpSessionId(options);
  const state = ctx.state;
  let result: Record<string, unknown>;
  let session: raw.RawStatus;
  if (sessionId !== null) {
    await state.connect();
    const owner = raw.ownerOf(state, sessionId);
    if (owner === null) throw raw.unknownSession(sessionId);
    const named = target === null ? null : await explicitTarget(ctx, target);
    if (named !== null && named.key !== owner) {
      throw new Usage(`cdp --cdp-session ${sessionId} belongs to ${labelOf(state, owner)}, not ${named.label}; leave --target out or name ${labelOf(state, owner)}`);
    }
    const send = () => raw.sendToSession(state, sessionId, method, params, timeout);
    result = owner === raw.BROWSER ? await send() : await state.registry.holding(state.instance, owner, send);
    if (owner !== raw.BROWSER && raw.rawSessionOf(state, owner) === sessionId) noteRawThrottle(state, owner, method, params, liveWhile(state, owner));
    raw.adoptAttached(state, owner, sessionId, method, params, result);
    return callResult(method, labelOf(state, owner), raw.rawSessionOf(state, owner) === sessionId ? "kept" : "child", sessionId, result);
  }
  const named = await explicitTarget(ctx, target);
  let key: string;
  if (named !== null && named.key === raw.BROWSER) {
    key = raw.BROWSER;
    [result, session] = await raw.send(state, key, method, params, timeout);
  } else if (named !== null) {
    const targetId = named.key;
    key = targetId;
    [result, session] = await state.registry.holding(state.instance, targetId, () => raw.send(state, targetId, method, params, timeout));
    noteRawThrottle(state, targetId, method, params, liveWhile(state, targetId));
  } else {
    const page = await state.page();
    refuseRawOnBorrowed(ctx, page, method);
    key = page.targetId;
    [result, session] = await raw.send(state, key, method, params, timeout);
    noteRawThrottle(state, key, method, params, liveWhile(state, key));
  }
  raw.adoptAttached(state, key, raw.rawSessionOf(state, key), method, params, result);
  return callResult(method, labelOf(state, key), session, raw.rawSessionOf(state, key), result);
}

async function events(ctx: Ctx, options: Record<string, unknown>): Promise<Result> {
  const sessionId = cdpSessionId(options);
  const where = await listeningTarget(ctx, cdpTarget(options), sessionId);
  const data = raw.readEvents(ctx.state, where.key, {
    sessionId,
    match: options["match"] === undefined ? null : eventPattern(String(options["match"])),
    limit: wholeNumber(options["limit"], "cdp events --limit", 1, raw.EVENT_LIMIT),
    since: wholeNumber(options["since"], "cdp events --since", 0, Number.MAX_SAFE_INTEGER),
    clear: options["clear"] === true,
  });
  data["target"] = where.label;
  const shown = data["events"] as Record<string, unknown>[];
  const lines = shown.map((event) => `#${String(event["seq"])} ${String(event["method"])}${event["sessionId"] ? ` [${String(event["sessionId"])}]` : ""} ${dumps(pyValue(event["params"]), "compact")}`);
  const dropped = Number(data["dropped"]);
  const more = Number(data["more"]);
  if (more > 0) lines.push(`(${more} more matching; ${options["since"] === undefined ? "--limit shows more" : `next: --since ${String(data["next"])}`})`);
  if (dropped > 0) lines.push(`(${dropped} older events dropped to keep the buffer under its limits)`);
  const attached = raw.sessionInfo(ctx.state, where.key)["attached"] === true;
  const empty = attached ? "(no events)" : `(no events: no cdp session on ${where.label} yet; turn a domain on with \`cdp Domain.enable\`)`;
  const answer = new Result(data, lines.length > 0 ? lines.join("\n") : empty, true);
  answer.whole = options["clear"] === true;
  return listened(answer, where);
}

async function wait(ctx: Ctx, options: Record<string, unknown>, args: string[]): Promise<Result> {
  need(args, 1, CDP_SUBCOMMAND_USAGE.wait);
  if (args.length > 1) throw new Usage(`Usage: ardia browse ${CDP_SUBCOMMAND_USAGE.wait}`);
  const pattern = eventPattern(args[0] as string);
  const timeout = options["timeout"] ? parseTimeout(options["timeout"] as string) : WAIT_TIMEOUT;
  const sessionId = cdpSessionId(options);
  const where = await listeningTarget(ctx, cdpTarget(options), sessionId);
  const event = await raw.waitForEvent(ctx.state, where.key, pattern, {
    sessionId,
    since: wholeNumber(options["since"], "cdp wait --since", 0, Number.MAX_SAFE_INTEGER),
    timeout,
  });
  const data = { target: where.label, pattern, event };
  const answer = new Result(data, `#${String(event["seq"])} ${String(event["method"])}\n${dumps(pyValue(event["params"]), "indented")}`, true);
  answer.whole = true;
  return listened(answer, where);
}

async function session(ctx: Ctx, options: Record<string, unknown>): Promise<Result> {
  const where = await listeningTarget(ctx, cdpTarget(options));
  const data = raw.sessionInfo(ctx.state, where.key);
  data["target"] = where.label;
  const children = data["children"] as raw.ChildSession[];
  const head = data["attached"]
    ? `${where.label}: ${data["sessionId"] === null ? "shared browser connection" : `session ${String(data["sessionId"])}`}, ${String(data["buffered"])} events buffered` +
      `${Number(data["dropped"]) > 0 ? `, ${String(data["dropped"])} dropped` : ""}`
    : `${where.label}: no cdp session yet (the next cdp call attaches one)`;
  const lines = [head, ...children.map((child) => `  child ${child.sessionId} ${child.type ?? "?"} ${child.url ?? ""}`.trimEnd())];
  return listened(new Result(data, lines.join("\n"), true), where);
}

async function reset(ctx: Ctx, options: Record<string, unknown>): Promise<Result> {
  const where = await listeningTarget(ctx, cdpTarget(options));
  const data = await raw.resetSession(ctx.state, where.key);
  data["target"] = where.label;
  const cleared = String(data["cleared"]);
  let text: string;
  const children = Number(data["childrenDetached"]);
  const kept = Number(data["childrenKept"]);
  const childText = `${children > 0 ? `, detached ${children} child session${children === 1 ? "" : "s"}` : ""}${kept > 0 ? `; Ardia didn't confirm detaching ${kept} more` : ""}`;
  if (data["sessionId"] === null) text = `✓ No cdp session on ${where.label}; cleared ${cleared} events${childText}`;
  else if (data["detached"] === true) text = `✓ Detached the cdp session on ${where.label} and cleared ${cleared} events`;
  else {
    text =
      `✓ Cleared ${cleared} events and forgot the cdp session ${String(data["sessionId"])} on ${where.label}; ` +
      "Ardia didn't confirm detaching it (it may be gone already), so the next cdp call attaches a new one";
  }
  return new Result(data, text, true);
}

export async function cmdCdp(ctx: Ctx, argv: string[]): Promise<Result> {
  const { sub, options, args } = checkCdpArgs(argv);
  try {
    if (sub === "events") return await events(ctx, options);
    if (sub === "wait") return await wait(ctx, options, args);
    if (sub === "session") return await session(ctx, options);
    if (sub === "reset") return await reset(ctx, options);
    return await callMethod(ctx, options, args);
  } catch (error) {
    if (error instanceof Gated) throw error.during("cdp");
    throw error;
  }
}

register("cdp", cmdCdp);
