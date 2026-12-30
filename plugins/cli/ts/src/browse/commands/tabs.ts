import { quote } from "../../json.ts";
import { type Browser } from "../cdp/browser.ts";
import { Cancelled, currentSignal, shield, sleep, untilCancelled } from "../cdp/cancel.ts";
import { BrowseError, CdpError, ConnectionLost, OutcomeUnknown, Usage } from "../daemon-errors.ts";
import { Result } from "../daemon/render.ts";
import { flag } from "../metrics.ts";
import { formatG } from "../../util/numbers.ts";
import { appCall, appTabMap, ControlRefused, isErrorPageUrl, listedAppTab, notReached, tabsInProfile, WINDOWS_TIMEOUT } from "../state/apptabs.ts";
import { type Element, type Page, quiet } from "../state/page.ts";
import { type State, type TabRow } from "../state/state.ts";
import * as temptabs from "../state/temptabs.ts";
import { monotonic } from "../state/wait.ts";
import { describeRedirect, firstPageOf, newTab, offscreenNote, pageTitle, PROFILE_NEEDS_NAME, showTab } from "./core.ts";
import { Ctx, wantsShow } from "./ctx.ts";
import { whileInFront } from "../state/front.ts";
import { TimedOut, within } from "../changes/observe.ts";
import { register } from "./index.ts";
import { need, normalizeUrl, parse } from "./parse.ts";
import { openingTab } from "./opening.ts";
import { leanOffNotice, pageModes } from "./setup.ts";

export const APPEAR_WAIT = 3.0;
export const DIALOG_FALLBACK_TIMEOUT = 5.0;

export function tabLine(tab: TabRow, _session: string): string {
  const notes: string[] = [];
  if (tab.openedBy) notes.push(tab.openedBySession ? "opened by this session" : `opened by session ${tab.openedBy}`);
  const users = (Array.isArray(tab["usedBy"]) ? (tab["usedBy"] as unknown[]) : []).filter((user) => user !== tab["openedBy"]);
  if (users.length > 0) notes.push(`in use by session ${users.join(", ")}`);
  const app = tab.appTabId ? ` ${tab.appTabId} ` : "";
  const extra = notes.length > 0 ? ` (${notes.join("; ")})` : "";
  return `${tab.active ? "→" : " "} [${tab.tabId}]${app} ${String(tab.title || tab.url)} - ${String(tab.url)}${extra}`;
}

export async function closeTab(ctx: Ctx, which: string | undefined, options: { detachBorrowed?: boolean } = {}): Promise<Result> {
  const state = ctx.state;
  await state.refreshTargets();
  const targetId = which !== undefined ? await state.findTab(which) : state.current;
  if (targetId === null) throw new BrowseError("This session has no current tab to close", null, "no_session_tab");
  if (state.mustClose.has(targetId)) {
    throw new BrowseError(`Tab [${state.tabId(targetId)}] is already being closed (an earlier \`tab close\` was interrupted)`, null, "tab_closing");
  }
  if (!state.opened.has(targetId)) await state.readoptOpenedTabs();
  const cliOpened = state.opened.has(targetId) || (!options.detachBorrowed && state.registry.isCliOpened(state.instance, targetId));
  if (!cliOpened) {
    if (options.detachBorrowed) {
      const tab = state.tabId(targetId);
      if (state.current === targetId) state.current = null;
      if (state.attached === targetId) state.attached = null;
      flag("script_tab_detached", true);
      return new Result({ detached: tab, targetId }, `✓ Detached tab [${tab}]`);
    }
    throw new BrowseError(`Tab [${state.tabId(targetId)}] is one of the user's tabs; ardia browse only closes tabs this session opened`, null, "borrowed_tab");
  }
  if (!state.registry.reserveClose(state.instance, targetId)) {
    const users = state.registry.others(state.instance)[1].get(targetId) ?? [];
    const named = users.length > 0 ? users : ["another session"];
    throw new BrowseError(`Tab [${state.tabId(targetId)}] is in use by session ${named.join(", ")}, so it stays open`, null, "tab_in_use");
  }
  const tab = state.tabId(targetId);
  const app = state.appTabs.get(targetId);
  try {
    await state.sendClose(targetId, () => (state.browser as Browser).send("Target.closeTarget", { targetId }));
  } catch (error) {
    state.registry.releaseClose(state.instance, targetId);
    if (error instanceof Cancelled) {
      flag("tab_close_interrupted", true);
      temptabs.mustClose(state, targetId, true);
      if (state.current === targetId) state.current = null;
    }
    throw error;
  }
  state.registry.finishClose(state.instance, targetId);
  state.dropRecorded(app);
  state.forgetTarget(targetId);
  return new Result({ closed: tab, targetId }, `✓ Tab [${tab}] closed`);
}

export const TAB_FLAGS = { "--label": "value", "--show": "bool", "--background": "bool", "--profile": "value", "--lean": "bool", "--instant-motion": "bool", "--tab": "value", "--foreground": "bool", "--fresh": "bool" } as const;

const CLONE_ONLY = ["tab", "foreground", "fresh"];
export const CLONE_WAIT = 3.0;
export const CLONE_POLL = 0.1;
const CLONE_GRACE = 1.0;
const CLOSED = "so the copy was closed";

export function cloneParams(options: Record<string, unknown>, session: string): Record<string, unknown> {
  const params: Record<string, unknown> = { background: options["foreground"] !== true, preserveState: options["fresh"] !== true, session };
  const tab = options["tab"];
  if (typeof tab === "string" && tab !== "") params["tab"] = tab;
  return params;
}

export function cloneSession(key: string): string {
  return `cli-${key.replace(/[^A-Za-z0-9._-]/gu, "-")}`.slice(0, 64);
}

const UNKNOWN_AFTER_SENDING = ["timeout", "too_long", "bad_reply", "unreachable"];

export function cloneRefusal(error: unknown): BrowseError | null {
  if (!(error instanceof ControlRefused)) return null;
  const unreached = notReached(error);
  if (unreached !== null) return unreached;
  if (error.code === "unknown_method") return new BrowseError("This Ardia can't clone a tab yet; update Ardia", null, "tab_clone_unsupported");
  if (error.code === "no_window") return new BrowseError(`${error.message} Private tabs are never cloned.`, null, "tab_gone");
  if (UNKNOWN_AFTER_SENDING.includes(error.code)) return new OutcomeUnknown("`tab clone`", error.message);
  if (error.code === "not_connected" || error.code === "unsafe") return null;
  return new BrowseError(error.message, null, "tab_clone_refused");
}

export function directAppTab(which: string | undefined, labels: ReadonlyMap<string, string>): boolean {
  return which === undefined || (which.startsWith("tab-") && !labels.has(which));
}

async function sourceAppTab(ctx: Ctx, which: string | undefined): Promise<string | undefined> {
  const state = ctx.state;
  if (directAppTab(which, state.labels)) return which;
  await state.refreshTargets();
  const targetId = await state.findTab(which as string);
  const app = await listedAppTab(state, targetId, { created: state.created.has(targetId) });
  if (!app) throw new BrowseError(`Ardia doesn't list tab [${state.tabId(targetId)}], so it can't be cloned`, null, "tab_gone");
  return app;
}

export type CopyWait = { target: string | null; waited: number; loading: boolean };

export async function copyTarget(
  state: State,
  clone: string,
  options: { preserved: boolean; timeout: number; now?: () => number; pause?: (seconds: number) => Promise<void> },
): Promise<CopyWait> {
  const { preserved, timeout, now = monotonic, pause = sleep } = options;
  const began = now();
  const last = began + (preserved ? Math.max(CLONE_WAIT, timeout) : timeout);
  let loadedBy = began;
  let loading = false;
  for (;;) {
    const left = () => Math.max(0, last - now());
    if (left() > 0) {
      await state.refreshTargets(left()).catch((error: unknown) => {
        if (!quiet(error)) throw error;
      });
    }
    const seen = await appTabMap(state, Math.min(WINDOWS_TIMEOUT * 2, left()), (rows) => {
      const row = rows.find((one) => one.id === clone);
      loading = !preserved && row !== undefined && typeof row["targetId"] !== "string" && !isErrorPageUrl(row["url"]);
    }).catch((error: unknown) => {
      if (error instanceof Cancelled) throw error;
      return new Map<string, string>();
    });
    const at = now();
    for (const [target, app] of seen) if (app === clone) return { target, waited: at - began, loading: false };
    if (loading) loadedBy = at;
    const until = preserved ? began + CLONE_WAIT : loading ? last : Math.min(last, loadedBy + CLONE_WAIT);
    if (at >= until) return { target: null, waited: at - began, loading };
    await pause(Math.min(CLONE_POLL, until - at));
    const woke = now();
    if (woke >= last) return { target: null, waited: woke - began, loading };
  }
}

type Landed = { url: string; title: string; redirect: ReturnType<typeof describeRedirect> };

async function titleAt(state: State, target: string, url: string, left: number): Promise<string> {
  try {
    if (left > 0) await state.refreshTargets(Math.min(left, WINDOWS_TIMEOUT));
  } catch (error) {
    if (!quiet(error)) throw error;
  }
  const info = state.targetInfos.get(target);
  return info?.["url"] === url ? String(info["title"] ?? "") : "";
}

type Copied = { target: string; note: string | null; landed: Landed | null } | { target: null; problem: string };

async function usableCopy(ctx: Ctx, clone: string, requested: string | null): Promise<Copied> {
  const loadsItself = requested !== null;
  const { state, timeout } = ctx;
  const began = monotonic();
  const { target, waited, loading } = await copyTarget(state, clone, { preserved: !loadsItself, timeout });
  const late = (seconds: number) => `the copy's page was still loading after ${formatG(Math.round(seconds))}s`;
  if (target === null) return { target, problem: loading ? late(waited) : `this session couldn't reach the copy's page within ${formatG(Math.round(waited))}s` };
  if (!loadsItself) return { target, note: null, landed: null };
  const inTime = <T>(work: Promise<T>) => within(work, Math.max(0, began + timeout + CLONE_GRACE - monotonic()));
  state.tabOpening(target);
  try {
    const page = await inTime(state.page(target));
    const note = await inTime(firstPageOf(page, Math.max(0, timeout - (monotonic() - began)), timeout));
    const url = page.url;
    const redirect = describeRedirect(requested, url);
    const title = redirect === null ? "" : await titleAt(state, target, url, timeout - (monotonic() - began));
    return { target, note, landed: { url, title, redirect } };
  } catch (error) {
    state.tabOpenFailed(target);
    state.forgetTarget(target);
    if (error instanceof TimedOut) return { target: null, problem: late(timeout) };
    if (!(error instanceof BrowseError) || (error.code !== "timeout" && error.code !== "navigation_failed")) throw error;
    return { target: null, problem: error.code === "timeout" ? late(timeout) : "the copy's page failed to load" };
  }
}

async function dropInterrupted(ctx: Ctx, clone: string, session: string): Promise<void> {
  await shield(async () => {
    const dropped = await dropUnpairedCopy(ctx, clone, session);
    if (dropped !== CLOSED) ctx.state.addNotice(`An interrupted \`tab clone\` made a copy, ${dropped}`);
  });
}

function askForCopy(state: State, params: Record<string, unknown>): Promise<Record<string, unknown>> {
  const signal = currentSignal();
  const unsent = new AbortController();
  const stop = () => unsent.abort();
  signal?.addEventListener("abort", stop, { once: true });
  if (signal?.aborted) stop();
  const sent = () => signal?.removeEventListener("abort", stop);
  return (appCall(state, "tabs.clone", params, WINDOWS_TIMEOUT, unsent.signal, sent) as Promise<Record<string, unknown>>).finally(sent);
}

function ownCopy(ctx: Ctx, targetId: string, clone: string): void {
  const state = ctx.state;
  state.noteTabCreated(targetId);
  state.opened.add(targetId);
  state.created.add(targetId);
  state.registry.noteOpened(state.instance, targetId);
  state.appTabs.set(targetId, clone);
  state.tabOpened(targetId);
  state.tabId(targetId);
  state.current = targetId;
  state.attached = null;
  if (state.pinTab) state.pinnedTarget = targetId;
}

async function dropUnpairedCopy(ctx: Ctx, clone: string, session: string): Promise<string> {
  try {
    const answer = (await appCall(ctx.state, "tabs.closeClone", { tab: clone, session })) as Record<string, unknown>;
    return answer["closed"] === true ? CLOSED : `and the copy ${clone} is still open`;
  } catch (error) {
    return `and closing the copy ${clone} failed (${error instanceof Error ? error.message : String(error)})`;
  }
}

async function cloneTab(ctx: Ctx, options: Record<string, unknown>): Promise<Result> {
  const state = ctx.state;
  const tab = await sourceAppTab(ctx, options["tab"] as string | undefined);
  const session = cloneSession(state.config.key || state.session);
  const params = cloneParams({ ...options, tab }, session);
  let reply: Record<string, unknown>;
  const ask = () => askForCopy(state, params);
  const cloning = params["background"] === false ? whileInFront(state.config.browseFd, ask) : ask();
  try {
    reply = await untilCancelled(cloning);
  } catch (error) {
    if (error instanceof Cancelled) {
      cloning.then(
        (late) => {
          if (typeof late["tabId"] === "string") void dropInterrupted(ctx, late["tabId"], session);
        },
        () => {},
      );
    }
    throw cloneRefusal(error) ?? error;
  }
  const clone = String(reply["tabId"] ?? "");
  const loadsItself = reply["preserved"] !== true && !["", "about:blank"].includes(String(reply["url"] ?? ""));
  let copy: Copied = { target: null, problem: "Ardia named no copy" };
  try {
    if (clone !== "") copy = await usableCopy(ctx, clone, loadsItself ? String(reply["url"]) : null);
  } catch (error) {
    await dropInterrupted(ctx, clone, session);
    throw error;
  }
  if (copy.target === null) {
    flag("tab_clone_unpaired", true);
    const dropped = clone === "" ? "" : `, ${await shield(() => dropUnpairedCopy(ctx, clone, session))}`;
    throw new BrowseError(`Ardia cloned ${String(reply["sourceTabId"])}, but ${copy.problem}${dropped}; the session stays on its current tab`, null, "tab_clone_unpaired");
  }
  const { target: targetId, note, landed } = copy;
  const url = landed?.url ?? String(reply["url"] ?? "");
  const redirect = landed?.redirect ?? null;
  ownCopy(ctx, targetId, clone);
  flag("tab_cloned", true);
  const data = {
    ...reply,
    ...(landed === null ? {} : { url }),
    ...(redirect === null ? {} : { title: landed?.title ?? "", requestedUrl: redirect.requestedUrl, redirected: true }),
    targetId,
    sessionTab: state.tabId(targetId),
    ...(note === null ? {} : { stillLoading: true }),
  };
  const kept = reply["preserved"] === true ? "with its history, session storage and scroll" : "as a fresh load";
  const where = reply["background"] === false ? "" : " in the background";
  const result = new Result(data, `✓ Cloned ${String(reply["sourceTabId"])} into [${state.tabId(targetId)}] ${clone}${where}, ${kept}\n  ${url}${note === null ? "" : `\n${note}`}`);
  result.notice = redirect?.notice ?? null;
  return result;
}

export async function cmdTab(ctx: Ctx, argv: string[]): Promise<Result> {
  const [options, args] = parse(argv, TAB_FLAGS);
  const action = args[0] ?? "list";
  const profile = (options["profile"] as string | undefined) ?? null;
  if (profile === "") throw new Usage(PROFILE_NEEDS_NAME);
  if (profile !== null && action !== "new" && action !== "list") throw new Usage("tab --profile only applies to `tab new` and `tab list`");
  if (action !== "new" && (options["lean"] || options["instant_motion"])) {
    throw new Usage("--lean and --instant-motion only apply to `tab new`");
  }
  if (action !== "clone" && CLONE_ONLY.some((key) => options[key] !== undefined)) {
    throw new Usage("--tab, --foreground and --fresh only apply to `tab clone`");
  }
  const state = ctx.state;
  await state.connect();
  if (action === "list") {
    await state.refreshTargets();
    const all = state.describeTabs(await appTabMap(state));
    const tabs = profile === null ? all : await tabsInProfile(state, all, profile);
    return new Result({ tabs }, tabs.map((tab) => tabLine(tab, state.session)).join("\n") || "No tabs");
  }
  if (action === "new") {
    const label = (options["label"] as string | undefined) ?? null;
    const hasMode = Boolean(options["lean"] || options["instant_motion"]);
    const tabOptions: Record<string, unknown> = { ...ctx.options };
    if (options["lean"]) tabOptions["lean"] = true;
    if (options["instant_motion"]) tabOptions["instant_motion"] = true;
    const tabCtx = hasMode ? new Ctx(state, tabOptions, ctx.cwd, ctx.env, ctx.stdin, "tab") : ctx;
    const activate = options["background"] !== true;
    const requested = args[1] ? normalizeUrl(args[1]) : null;
    const page = await openingTab(state, { activate }, (created) => newTab(tabCtx, args[1] ?? null, label, false, wantsShow(ctx, options), created, activate, profile));
    const redirect = describeRedirect(requested, page.url);
    const data: Record<string, unknown> = {
      tabId: state.tabId(page.targetId),
      targetId: page.targetId,
      url: page.url,
      ...(profile ? { profile } : {}),
      ...(redirect ? { requestedUrl: redirect.requestedUrl, redirected: true } : {}),
    };
    let text = page.url || "about:blank";
    if (options["lean"] && !pageModes(page).lean) {
      const off = leanOffNotice(page);
      data["lean"] = false;
      data["leanOff"] = off.code;
      text += `\n${off.text}`;
    }
    const result = new Result(data, text);
    result.notice = redirect?.notice ?? null;
    return result;
  }
  const namesLabel = args.length === 1 && state.labels.has(action) && !CLONE_ONLY.some((key) => options[key] !== undefined);
  if (action === "clone" && !namesLabel) return cloneTab(ctx, options);
  if (action === "close") return closeTab(ctx, args[1]);
  if (action === "focus" && !namesLabel) return focusTabCmd(ctx, args[1]);
  let targetId: string;
  if (action === "active") {
    targetId = await state.takeActive();
  } else {
    await state.refreshTargets();
    targetId = await state.findTab(action);
    state.current = targetId;
    state.attached = null;
    if (state.pinTab) state.pinnedTarget = targetId;
  }
  let page = await state.page(targetId);
  if (wantsShow(ctx, options)) {
    page = await showTab(ctx, page);
    targetId = page.targetId;
  }
  const title = await pageTitle(page);
  await appTabMap(state);
  const data = { tabId: state.tabId(targetId), appTabId: state.appTabs.get(targetId) ?? null, targetId, title, url: page.url };
  return new Result(data, `✓ ${title}\n  ${page.url}${offscreenNote(state)}`);
}

async function focusAppTab(state: State, targetId: string, appTabId: string): Promise<string | null> {
  let windowId: string | null = null;
  try {
    const reply = (await appCall(state, "tabs.focus", { tab: appTabId })) as Record<string, unknown>;
    if (reply["focused"] !== true) {
      throw new BrowseError(`Ardia could not confirm focus on tab [${state.tabId(targetId)}]`, { targetId, appTabId }, "focus_unconfirmed");
    }
    windowId = typeof reply["window"] === "string" ? reply["window"] : null;
  } catch (error) {
    if (error instanceof ControlRefused && error.code === "unknown_method") {
      await appCall(state, "activate_tab", { tab: appTabId });
      const windows = (await appCall(state, "windows", {})) as unknown;
      const list = Array.isArray(windows) ? (windows as Record<string, unknown>[]) : [];
      const owner = list.find((win) => Array.isArray(win["tabs"]) && (win["tabs"] as Record<string, unknown>[]).some((t) => t["id"] === appTabId));
      const ownerId = owner && typeof owner["id"] === "string" ? owner["id"] : null;
      if (!ownerId) {
        throw new BrowseError(`Tab [${state.tabId(targetId)}] has no focusable window`, { targetId, appTabId }, "focus_unconfirmed");
      }
      await appCall(state, "windows.focus", { window: ownerId });
      const after = (await appCall(state, "windows", {})) as unknown;
      const afterList = Array.isArray(after) ? (after as Record<string, unknown>[]) : [];
      const confirmed = afterList.some(
        (win) =>
          win["id"] === ownerId &&
          win["focused"] === true &&
          Array.isArray(win["tabs"]) &&
          (win["tabs"] as Record<string, unknown>[]).some((t) => t["id"] === appTabId && t["active"] === true),
      );
      if (!confirmed) {
        throw new BrowseError(`Ardia could not confirm focus on tab [${state.tabId(targetId)}]`, { targetId, appTabId, window: ownerId }, "focus_unconfirmed");
      }
      windowId = ownerId;
    } else if (error instanceof ControlRefused) {
      throw new BrowseError(error.message, { targetId, appTabId, controlCode: error.code }, "focus_unconfirmed");
    } else {
      throw error;
    }
  }
  return windowId;
}

export async function focusTabCmd(ctx: Ctx, which: string | undefined): Promise<Result> {
  const state = ctx.state;
  await state.refreshTargets();
  const targetId = which !== undefined ? await state.findTab(which) : state.current;
  if (targetId === null) throw new BrowseError("This session has no current tab to focus", null, "no_session_tab");
  const appTabId = await listedAppTab(state, targetId, { created: state.created.has(targetId) });
  if (!appTabId) {
    throw new BrowseError(
      `Ardia doesn't list tab [${state.tabId(targetId)}] in a visible window, so foreground focus cannot be confirmed`,
      { targetId },
      "focus_unconfirmed",
    );
  }
  const windowId = await whileInFront(state.config.browseFd, () => focusAppTab(state, targetId, appTabId));
  state.current = targetId;
  state.attached = null;
  if (state.pinTab) state.pinnedTarget = targetId;
  const page = await state.page(targetId);
  const title = await pageTitle(page);
  const data = { ok: true, focused: true, tabId: state.tabId(targetId), appTabId, targetId, window: windowId, title, url: page.url };
  return new Result(data, `✓ Focused [${state.tabId(targetId)}] ${title}\n  ${page.url}`);
}

export async function cmdWindow(ctx: Ctx, argv: string[]): Promise<Result> {
  const [, args] = parse(argv);
  if (args.length === 0 || args[0] !== "new") throw new Usage("Usage: ardia browse window new [url]");
  const page = await openingTab(ctx.state, { activate: true }, (created) => newTab(ctx, args[1] ?? null, null, true, false, created));
  return new Result({ tabId: ctx.state.tabId(page.targetId), url: page.url }, page.url || "about:blank");
}

export async function elementBox(page: Page, element: Element): Promise<[number, number, number, number] | null> {
  let quads: unknown;
  try {
    quads = (await page.send("DOM.getContentQuads", { backendNodeId: element.backendId }, { session: page.sessionFor(element.frame) }))["quads"];
  } catch (error) {
    if (!(error instanceof CdpError) || !error.cdpMessage.includes("content quads")) throw error;
    return null;
  }
  let best: [number, number, number, number, number] | null = null;
  for (const quad of Array.isArray(quads) ? (quads as number[][]) : []) {
    const xs = quad.filter((_, index) => index % 2 === 0);
    const ys = quad.filter((_, index) => index % 2 === 1);
    const area = (Math.max(...xs) - Math.min(...xs)) * (Math.max(...ys) - Math.min(...ys));
    if (area > 1 && (best === null || area > best[0])) best = [area, Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)];
  }
  return best === null ? null : [best[1], best[2], best[3], best[4]];
}

function pyRound(value: number): number {
  const floor = Math.floor(value);
  const rest = value - floor;
  if (rest > 0.5) return floor + 1;
  if (rest < 0.5) return floor;
  return floor % 2 === 0 ? floor : floor + 1;
}

export async function cmdFrame(ctx: Ctx, argv: string[]): Promise<Result> {
  const [, args] = parse(argv);
  need(args, 1, "frame <selector|@ref|name|url|main>");
  const state = ctx.state;
  let page = await state.page();
  await page.refreshFrames();
  const target = args[0] as string;
  if (target === "main") {
    state.frames.delete(page.targetId);
    return new Result({ frame: "main" });
  }
  let frameId: string | null = null;
  for (const frame of page.frames.values()) {
    if (frame.parent && (frame.name === target || frame.url === target || (frame.url.includes(target) && [...target].length > 3))) {
      frameId = frame.id;
      break;
    }
  }
  if (frameId === null) {
    let element: Element;
    [page, element] = await state.locate(target, null, APPEAR_WAIT);
    const described = await page.send("DOM.describeNode", { backendNodeId: element.backendId }, { session: page.sessionFor(element.frame) });
    const node = described["node"];
    const found = node !== null && typeof node === "object" ? (node as Record<string, unknown>)["frameId"] : undefined;
    frameId = typeof found === "string" && found ? found : null;
    if (frameId === null || !page.frames.has(frameId)) {
      const box = frameId !== null ? await elementBox(page, element) : null;
      if (box === null) throw new BrowseError(`${target} isn't an iframe this tab can reach (ardia browse doesn't attach cross-process iframes)`);
      flag("frame_cross_process_box", true);
      const [left, top, right, bottom] = box.map(pyRound) as [number, number, number, number];
      throw new BrowseError(
        `${target} is a cross-process iframe, which ardia browse can't enter, but the mouse reaches it: it sits at ` +
          `${left},${top} to ${right},${bottom} in the viewport. Click a point inside it with \`mouse move <x> <y>\`, ` +
          "`mouse down` and `mouse up` (in one batch), then `screenshot` to see what changed",
        { box: [left, top, right, bottom] },
        "cross_process_frame",
      );
    }
  }
  state.frames.set(page.targetId, frameId);
  return new Result({ frame: frameId, url: page.frames.get(frameId)?.url });
}

async function dismissLeftOpen(page: Page, seen: number): Promise<void> {
  if (page.dialog === null || page.session === null || page.dialogEvents !== seen) return;
  try {
    await page.send("Page.handleJavaScriptDialog", { accept: false }, { timeout: DIALOG_FALLBACK_TIMEOUT });
  } catch (error) {
    if (error instanceof ConnectionLost || error instanceof Cancelled) throw error;
    return;
  }
  if (page.dialogEvents === seen) page.dialog = null;
  flag("dialog_dismissed_after_failure", true);
}

const DIALOG_BEFORE_ATTACH =
  "The page isn't answering, most likely because a JavaScript dialog opened before this session attached to the tab. " +
  "Ardia lets only a session that was watching when a dialog opened answer it, so answer it in the tab, then run the command again";

function noDialogShowing(error: unknown): boolean {
  return error instanceof CdpError && error.cdpMessage.includes("No dialog is showing");
}

export async function cmdDialog(ctx: Ctx, argv: string[]): Promise<Result> {
  const [, args] = parse(argv);
  const action = args[0] ?? "status";
  if (action !== "status" && action !== "accept" && action !== "dismiss") throw new Usage("Usage: ardia browse dialog accept [text] | dismiss | status");
  const page = await ctx.state.page(null, true);
  const dialog = page.dialog;
  if (action === "status") {
    if (!dialog && page.enableBlocked) {
      return new Result({ hasDialog: null, unanswered: true }, `? ${DIALOG_BEFORE_ATTACH}`, true);
    }
    if (!dialog) return new Result({ hasDialog: false }, "✓ No dialog is currently open");
    const message = dialog["message"] ?? "";
    return new Result(
      { hasDialog: true, type: dialog["type"] ?? null, message: dialog["message"] ?? null, defaultPrompt: dialog["defaultPrompt"] ?? null },
      `Dialog open: ${String(dialog["type"] ?? "None")} ${quote(String(message), false)}`,
      true,
    );
  }
  if (!dialog && !page.enableBlocked) throw new BrowseError("No dialog is currently open");
  const params: Record<string, unknown> = { accept: action === "accept" };
  if (action === "accept" && args.length > 1) params["promptText"] = args.slice(1).join(" ");
  const seen = page.dialogEvents;
  await shield(async () => {
    try {
      await page.send("Page.handleJavaScriptDialog", params, { timeout: DIALOG_FALLBACK_TIMEOUT });
    } catch (error) {
      if (noDialogShowing(error)) {
        if (page.enableBlocked) throw new BrowseError(DIALOG_BEFORE_ATTACH, null, "dialog_blocked");
        if (page.dialogEvents === seen) page.dialog = null;
        throw new BrowseError("No dialog is currently open");
      }
      if (!(error instanceof ConnectionLost)) await dismissLeftOpen(page, seen);
      throw error;
    }
  });
  if (page.dialogEvents === seen) page.dialog = null;
  return new Result({ handled: action });
}

register("tab", cmdTab);
register("window", cmdWindow);
register("frame", cmdFrame);
register("dialog", cmdDialog);
