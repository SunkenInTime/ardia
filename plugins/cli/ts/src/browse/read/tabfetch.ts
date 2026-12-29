import { BrowseError } from "../daemon-errors.ts";
import type { Ctx } from "../commands/ctx.ts";
import { cmdTab } from "../commands/tabs.ts";
import type { Page } from "../state/page.ts";
import { activeTarget, targetScope } from "../state/state.ts";
import { neutralize, stripLoneSurrogates } from "../untrusted.ts";
import { extractHtml } from "./readurl.ts";

export const MAX_URLS = 50;
export const DEFAULT_CONCURRENCY = 6;
export const MAX_TIMEOUT = 60;
export const MAX_BYTES = 2 * 1024 * 1024;
export const TOTAL_BYTES = 8 * 1024 * 1024;
export const MAX_OVERALL = 75;
export const CALL_MARGIN = 10;
export const DEADLINE = "deadline";
export const NOT_STARTED = "not_started";
export const HTML_START = /^\s*<(?:!doctype|html|head|body)/iu;

export const FETCH_ALL = `async (urls, maxBytes, totalBytes, concurrency, timeoutMs, deadlineMs, selector, autoMain) => {
  const out = new Array(urls.length).fill(null);
  const controls = new Set();
  let next = 0;
  let budget = totalBytes;
  let stopped = false;
  const textual = (type) => type === "" || /^text\\/|json|xml|javascript|markdown|x-www-form-urlencoded/i.test(type);
  const isHtml = (type, body) => type.toLowerCase().includes("html") || (type === "" && /${HTML_START.source}/i.test(body));
  const sliceHtml = (body, sel, limitBytes) => {
    const doc = new DOMParser().parseFromString(body, "text/html");
    const title = doc.title ? String(doc.title).replace(/\\s+/g, " ").trim() : "";
    const allHits = [...doc.querySelectorAll(sel)];
    const hitSet = new Set(allHits);
    const hits = [];
    for (const el of allHits) {
      let nested = false;
      for (let p = el.parentElement; p; p = p.parentElement) {
        if (hitSet.has(p)) {
          nested = true;
          break;
        }
      }
      if (!nested) hits.push(el);
    }
    if (hits.length === 0) return { body: "", title, matched: 0, cut: false };
    const enc = new TextEncoder();
    const dec = new TextDecoder("utf-8", { fatal: false });
    let out = "";
    let used = 0;
    let cut = false;
    for (const el of hits) {
      const piece = el.outerHTML;
      const sep = out ? "\\n" : "";
      const encoded = enc.encode(sep + piece);
      if (limitBytes > 0 && used + encoded.byteLength > limitBytes) {
        let room = Math.max(0, limitBytes - used);
        while (room > 0 && (encoded[room] & 0xc0) === 0x80) room -= 1;
        if (room > 0) out += dec.decode(encoded.subarray(0, room));
        cut = true;
        break;
      }
      out += sep + piece;
      used += encoded.byteLength;
    }
    return { body: out, title, matched: hits.length, cut };
  };
  const mainHtml = (body) => {
    if (typeof DOMParser !== "function") return null;
    const doc = new DOMParser().parseFromString(body, "text/html");
    const title = doc.title ? String(doc.title).replace(/\\s+/g, " ").trim() : "";
    const mains = [...doc.querySelectorAll("main")];
    if (mains.length !== 1) return null;
    const clone = mains[0].cloneNode(true);
    for (const ignored of clone.querySelectorAll("script,style,noscript,template,svg,nav,footer")) ignored.remove();
    const text = (clone.textContent || "").replace(/\\s+/g, " ").trim();
    if (text.length < 120) return null;
    return { body: mains[0].outerHTML, title };
  };
  const decoderFor = (type) => {
    const named = /charset=([^;\\s]+)/i.exec(type);
    try { return new TextDecoder(named ? named[1].replace(/["']/g, "") : "utf-8"); } catch (error) { return new TextDecoder("utf-8"); }
  };
  const one = async (index) => {
    const url = urls[index];
    const control = new AbortController();
    controls.add(control);
    let timedOut = false;
    const timer = setTimeout(() => { timedOut = true; control.abort(); }, timeoutMs);
    try {
      const response = await fetch(url, { credentials: "include", redirect: "follow", signal: control.signal });
      const type = response.headers.get("content-type") || "";
      const base = { url, status: response.status, ok: response.ok, finalUrl: response.url || url, contentType: type, redirected: response.redirected };
      if (!textual(type)) {
        try { await response.body?.cancel(); } catch (error) {}
        out[index] = { ...base, binary: true, body: "", truncated: false };
        return;
      }
      const decoder = decoderFor(type);
      let body = "";
      let got = 0;
      let truncated = false;
      if (response.body && response.body.getReader) {
        const reader = response.body.getReader();
        for (;;) {
          if (Math.min(maxBytes - got, budget) <= 0) {
            truncated = true;
            try { await reader.cancel(); } catch (error) {}
            break;
          }
          const { done, value } = await reader.read();
          if (done) break;
          const room = Math.max(0, Math.min(value.byteLength, maxBytes - got, budget));
          const piece = value.byteLength > room ? value.subarray(0, room) : value;
          got += piece.byteLength;
          budget -= piece.byteLength;
          body += decoder.decode(piece, { stream: true });
          if (piece.byteLength < value.byteLength) {
            truncated = true;
            try { await reader.cancel(); } catch (error) {}
            break;
          }
        }
        body += decoder.decode();
      } else {
        const whole = new Uint8Array(await response.arrayBuffer());
        const room = Math.max(0, Math.min(maxBytes, budget));
        const piece = whole.byteLength > room ? whole.subarray(0, room) : whole;
        budget -= piece.byteLength;
        body = decoder.decode(piece);
        truncated = piece.byteLength < whole.byteLength;
      }
      let parsedTitle = null;
      let selectorMatched = null;
      let mainScoped = false;
      const htmlDetected = isHtml(type, body);
      if (selector && htmlDetected) {
        try {
          const sliced = sliceHtml(body, selector, maxBytes);
          body = sliced.body;
          parsedTitle = sliced.title;
          selectorMatched = sliced.matched;
          if (sliced.cut) truncated = true;
        } catch (error) {
          if (!stopped) out[index] = { ...base, error: "bad selector " + JSON.stringify(selector) + ": " + String((error && error.message) || error) };
          return;
        }
      } else if (autoMain && htmlDetected) {
        const main = mainHtml(body);
        if (main) {
          body = main.body;
          parsedTitle = main.title;
          mainScoped = true;
        }
      }
      if (!stopped) out[index] = { ...base, binary: false, body, truncated, ...(htmlDetected ? { wasHtml: true } : {}), ...(mainScoped ? { mainScoped: true } : {}), ...(parsedTitle !== null ? { parsedTitle } : {}), ...(selectorMatched !== null ? { selectorMatched } : {}) };
    } catch (error) {
      if (!stopped) out[index] = { url, error: timedOut ? "timeout" : String((error && error.message) || error) };
    } finally {
      clearTimeout(timer);
      controls.delete(control);
    }
  };
  const workers = Array.from({ length: Math.min(concurrency, urls.length) }, async () => {
    while (!stopped && next < urls.length) {
      const index = next;
      next += 1;
      await one(index);
    }
  });
  let deadlineTimer = null;
  const deadline = new Promise((resolve) => {
    deadlineTimer = setTimeout(() => {
      stopped = true;
      for (const control of controls) control.abort();
      resolve();
    }, deadlineMs);
  });
  await Promise.race([Promise.all(workers), deadline]);
  clearTimeout(deadlineTimer);
  stopped = true;
  for (const control of controls) control.abort();
  return out.map((item, index) => item || { url: urls[index], error: index < next ? "${DEADLINE}" : "${NOT_STARTED}" });
}`;

export function overallSeconds(urls: number, concurrency: number, timeout: number): number {
  return Math.min(MAX_OVERALL, timeout * Math.ceil(urls / Math.max(concurrency, 1)));
}

export function urlOrigin(url: string): string {
  try {
    return new URL(url).origin;
  } catch {
    return "";
  }
}

export function looksHtml(type: string, body: string): boolean {
  const lower = type.toLowerCase();
  return lower.includes("html") || (lower === "" && HTML_START.test(body));
}

export function blockedReason(error: string, origin: string, overall: number): string {
  if (error === "timeout") return "timed out";
  if (error === DEADLINE) return `stopped at the ${overall} s limit for the whole command (fewer addresses, or --concurrency, finishes sooner)`;
  if (error === NOT_STARTED) return `not fetched: the ${overall} s limit for the whole command ran out first`;
  if (/failed to fetch|networkerror|load failed/iu.test(error)) {
    return `the page at ${origin || "this tab"} can't read it (another site that doesn't allow it, or the network failed); \`ardia browse read <url>\` loads it in a tab`;
  }
  return error;
}

export function contentOf(body: string, type: string, wasHtml = false, keepChrome = false, baseUrl = ""): { content: string; title: string } {
  if (wasHtml || looksHtml(type, body)) {
    const { content, title } = extractHtml(body, true, keepChrome, baseUrl);
    const lines = content.split("\n");
    return { content: title && lines[0] === title ? lines.slice(1).join("\n").trim() : content, title };
  }
  return { content: body.trim(), title: "" };
}

export type InTabFetch = {
  url: string;
  error: string | null;
  status: number | null;
  contentType: string;
  finalUrl: string;
  binary: boolean;
  truncated: boolean;
  body: string;
  title: string | null;
  selectorMatched: number | null;
  html: boolean;
  mainScoped: boolean;
};

function untrusted(text: string): string {
  return neutralize(stripLoneSurrogates(text));
}

export function inTabFetchOf(raw: Record<string, unknown>, requested = ""): InTabFetch {
  const url = String(raw["url"] ?? requested);
  const contentType = String(raw["contentType"] ?? "");
  const body = untrusted(String(raw["body"] ?? ""));
  const parsedTitle = raw["parsedTitle"];
  return {
    url,
    error: typeof raw["error"] === "string" ? raw["error"] : null,
    status: typeof raw["status"] === "number" ? raw["status"] : null,
    contentType,
    finalUrl: typeof raw["finalUrl"] === "string" ? raw["finalUrl"] : url,
    binary: Boolean(raw["binary"]),
    truncated: Boolean(raw["truncated"]),
    body,
    title: typeof parsedTitle === "string" && parsedTitle ? untrusted(parsedTitle) : null,
    selectorMatched: typeof raw["selectorMatched"] === "number" ? raw["selectorMatched"] : null,
    html: Boolean(raw["wasHtml"]) || looksHtml(contentType, body),
    mainScoped: Boolean(raw["mainScoped"]),
  };
}

export function extractedOf(item: InTabFetch, keepChrome: boolean): { content: string; title: string } {
  const extracted = contentOf(item.body, item.contentType, item.html, keepChrome, item.finalUrl);
  return { content: extracted.content, title: item.title ?? extracted.title };
}

export async function fetchInTab(
  page: Page,
  urls: readonly string[],
  selector: string | null,
  timeout: number,
  autoMain: boolean,
  concurrency = DEFAULT_CONCURRENCY,
): Promise<{ raw: unknown; overall: number }> {
  const seconds = Math.min(Math.max(timeout, 1), MAX_TIMEOUT);
  const overall = overallSeconds(urls.length, concurrency, seconds);
  const raw = await page.call(
    FETCH_ALL,
    [urls, MAX_BYTES, TOTAL_BYTES, concurrency, Math.round(seconds * 1000), overall * 1000, selector, autoMain],
    { frame: page.mainFrame, read: true, timeout: overall + CALL_MARGIN },
  );
  return { raw, overall };
}

export async function fetchingPage(ctx: Ctx): Promise<{ page: Page; notice: string | null }> {
  const state = ctx.state;
  const target = activeTarget(state);
  const scoped = targetScope.getStore() ?? null;
  if (scoped !== null && !state.targetInfos.has(scoped)) await state.refreshTargets();
  if (scoped !== null && !state.targetInfos.has(scoped)) throw new BrowseError("That tab was closed", { targetId: scoped }, "tab_gone");
  let notice: string | null = null;
  if (target === null || !state.targetInfos.has(target)) {
    await cmdTab(ctx, ["active"]);
    notice = `→ Read through your active tab [${state.tabId(state.current as string)}], as \`tab active\` picks it`;
  }
  const page = await state.page();
  await page.refreshFrames();
  return { page, notice };
}
