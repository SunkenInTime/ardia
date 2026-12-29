import { afterEach, describe, expect, test } from "bun:test";
import "./libc-loaded.ts";
import "../src/browse/commands/all.ts";
import { cmdRead } from "../src/browse/commands/read-page.ts";
import { cmdReadUrls, fetchedOf } from "../src/browse/commands/read-urls.ts";
import { Ctx } from "../src/browse/commands/ctx.ts";
import { answerDeadline } from "../src/browse/deadline.ts";
import { PythonCrash } from "../src/browse/errors.ts";
import { CLIENT_RULES, COMMAND_LIMIT, commandLimit, givenTimeout, MAX_GIVEN, queueWait, secondsOf, unclampedSecondsOf } from "../src/browse/limits.ts";
import { type PageRecord, readers } from "../src/browse/read/pages.ts";
import { DEFAULT_CONCURRENCY, FETCH_ALL, fetchInTab, inTabFetchOf, looksHtml, MAX_BYTES, TOTAL_BYTES } from "../src/browse/read/tabfetch.ts";
import type { Page } from "../src/browse/state/page.ts";
import { State } from "../src/browse/state/state.ts";

const crashLine = (value: unknown): string | null => (value instanceof PythonCrash ? value.line : null);

describe("one limits module behind the client deadline and the daemon's command limit", () => {
  test("a zero or missing --timeout falls through to the next source, exactly as Python's `or` did", () => {
    expect(commandLimit("wait", ["200000", "--timeout", "0"], 25)).toBe(230);
    expect(commandLimit("wait", ["200000", "--timeout", "0"], 25, CLIENT_RULES)).toBe(230);
    expect(commandLimit("script", ["--timeout=0"], 25)).toBe(120);
    expect(commandLimit("script", [], 25, CLIENT_RULES)).toBe(120);
    expect(commandLimit("click", ["--timeout", "0"], 25)).toBe(COMMAND_LIMIT);
    expect(commandLimit("read", [], 25)).toBe(600);
    expect(givenTimeout(["--", "--timeout", "5s"])).toBeUndefined();
    expect(queueWait("script", ["--timeout", "400s"])).toBe(400);
    expect(queueWait("script", ["--timeout", "5s"])).toBe(30);
    expect(queueWait("script", [])).toBe(90);
    expect(queueWait("read", [], 30, true)).toBe(570);
    expect(queueWait("read", [], 30, true, CLIENT_RULES)).toBe(570);
  });

  test("a NaN timeout keeps the floor like Python's max() instead of poisoning the deadline", () => {
    expect(commandLimit("wait", [], Number.NaN)).toBe(COMMAND_LIMIT);
    expect(commandLimit("wait", [], Number.NaN, CLIENT_RULES)).toBe(COMMAND_LIMIT);
    expect(answerDeadline(["wait"], "nan")).toBe(300 + COMMAND_LIMIT + 30);
    expect(answerDeadline(["click"], "nan")).toBe(300 + COMMAND_LIMIT + 30);
  });

  test("the daemon clamps a huge --timeout while the client keeps Python's overflow and parse crashes", () => {
    const huge = "9".repeat(400);
    expect(commandLimit("click", ["--timeout", "999999999s"], 25)).toBe(MAX_GIVEN + 30);
    expect(commandLimit("click", ["--timeout", "999999999s"], 25, CLIENT_RULES)).toBe(999999999 + 30);
    expect(commandLimit("click", ["--timeout", huge], 25)).toBe(MAX_GIVEN + 30);
    expect(commandLimit("click", ["--timeout", huge], 25, CLIENT_RULES)).toBe(Number.POSITIVE_INFINITY);
    expect(secondsOf(huge)).toBe(MAX_GIVEN);
    expect(unclampedSecondsOf(huge)).toBe(Number.POSITIVE_INFINITY);
    expect(crashLine(answerDeadline(["click", "--timeout", huge], 25000n))).toBe("OverflowError: timestamp out of range for C PyTime_t");
    expect(crashLine(answerDeadline(["click"], "soon"))).toBe("ValueError: could not convert string to float: 'soon'");
    expect(answerDeadline(["script", "--timeout", "200s"], 25000n)).toBe(300 + 230 + 30);
    expect(answerDeadline(["read"], 25000n, true)).toBe(570 + 600 + 30);
  });

  test("client and daemon read a duration the same way below the clamp, units and Unicode digits included", () => {
    for (const text of ["5", "5ms", "1.5s", "2m", " 3s ", "٥s", "10.25m", "5.", ".5", "5h", "s", "", "1e3", "-1s"]) {
      const daemon = secondsOf(text);
      expect({ text, client: unclampedSecondsOf(text) }).toEqual({ text, client: daemon });
    }
    expect(secondsOf("٥s")).toBe(5);
    expect(secondsOf("5h")).toBeUndefined();
  });
});

type Called = { script: string; args: unknown[]; timeout: number };

function liveState(url: string, answer: (urls: string[]) => unknown[]): { state: State; calls: Called[] } {
  const calls: Called[] = [];
  const state = new State({} as never, {} as never);
  (state as unknown as { registry: Record<string, unknown> }).registry = { claimOrphans: () => [], nonces: () => new Map(), noteUsing: () => {} };
  const browser = { closed: false, send: async () => ({ targetInfos: [] }), sendToTarget: async () => ({}) };
  state.browser = browser as never;
  state.connect = async () => browser as never;
  state.current = "T_LIVE";
  state.opened.add("T_LIVE");
  state.targetInfos.set("T_LIVE", { targetId: "T_LIVE", url, title: "Live", type: "page" } as never);
  state.pages.set("T_LIVE", {
    targetId: "T_LIVE",
    sessionId: "S_LIVE",
    mainFrame: "F_MAIN",
    url,
    browser,
    attaches: 1,
    crashed: false,
    needsEnable: false,
    attach: async () => {},
    enablePage: async () => {},
    refreshFrames: async () => {},
    call: async (script: string, args: unknown[], options: { timeout: number }) => {
      calls.push({ script, args, timeout: options.timeout });
      return answer(args[0] as string[]);
    },
  } as unknown as Page);
  return { state, calls };
}

const ARTICLE = `<html><head><title>Shared Guide</title></head><body><main><h1>Shared Guide</h1><p>${"Real server rendered paragraph text. ".repeat(12)}</p></main></body></html>`;

describe("read and read-urls run one in-tab fetch and one extraction", () => {
  const origFetchInTab = readers.fetchInTab;
  afterEach(() => {
    readers.fetchInTab = origFetchInTab;
  });

  test("both commands send the same page script with the same byte caps and a whole-millisecond timeout", async () => {
    const answer = (urls: string[]) => urls.map((url) => ({ url, finalUrl: url, status: 200, ok: true, contentType: "", binary: false, body: ARTICLE }));
    const viaUrls = liveState("https://docs.example/", answer);
    await cmdReadUrls(new Ctx(viaUrls.state, {}, process.cwd(), {}, null, "read-urls"), ["https://docs.example/a", "--timeout", "2.5", "--concurrency", "3"]);
    const viaRead = liveState("https://docs.example/", answer);
    await cmdRead(new Ctx(viaRead.state, {}, process.cwd(), {}, null, "read"), ["--fetch", "--timeout", "2500", "https://docs.example/a"]);
    const [urlsCall] = viaUrls.calls;
    const [readCall] = viaRead.calls;
    expect(urlsCall?.script).toBe(FETCH_ALL);
    expect(readCall?.script).toBe(FETCH_ALL);
    expect(urlsCall?.args.slice(0, 5)).toEqual([["https://docs.example/a"], MAX_BYTES, TOTAL_BYTES, 3, 2500]);
    expect(readCall?.args.slice(0, 5)).toEqual([["https://docs.example/a"], MAX_BYTES, TOTAL_BYTES, DEFAULT_CONCURRENCY, 2500]);
    expect(Number.isInteger(readCall?.args[4])).toBe(true);
  });

  test("the same in-page answer gives read and read-urls the same title, text and HTML decision", async () => {
    const raw = { url: "https://docs.example/a", finalUrl: "https://docs.example/a", status: 200, ok: true, contentType: "", binary: false, body: ARTICLE };
    const item = inTabFetchOf(raw);
    expect(item.html).toBe(true);
    const fromUrls = fetchedOf(raw, "https://docs.example", 0);
    readers.fetchInTab = async () => ({ raw: [raw], overall: 15 });
    const { state } = liveState("https://docs.example/", () => []);
    const result = await cmdRead(new Ctx(state, {}, process.cwd(), {}, null, "read"), ["--fetch", "https://docs.example/a"]);
    const page = ((result.data as Record<string, unknown>)["pages"] as PageRecord[])[0] as PageRecord;
    expect(page["title"]).toBe("Shared Guide");
    expect(fromUrls.title).toBe("Shared Guide");
    expect(String(page["text"])).toContain(fromUrls.content.slice(0, 120));
  });

  test("the page script and the extractor sniff HTML the same way for every content type", async () => {
    const bodies: Record<string, [string, string]> = {
      "/doc": ["", "  <!DOCTYPE html><html><body><p>hi</p></body></html>"],
      "/plain": ["", "just words < not a tag"],
      "/typed": ["text/html; charset=utf-8", "no markup at all"],
      "/json": ["application/json", '{"html": "<html>"}'],
      "/upper": ["", "<HTML><BODY>x</BODY></HTML>"],
    };
    const server = Bun.serve({
      port: 0,
      fetch(request) {
        const [type, body] = bodies[new URL(request.url).pathname] as [string, string];
        const stream = new ReadableStream({
          start(controller) {
            controller.enqueue(new TextEncoder().encode(body));
            controller.close();
          },
        });
        return new Response(stream, type ? { headers: { "content-type": type } } : {});
      },
    });
    try {
      const run = (0, eval)(FETCH_ALL) as (...args: unknown[]) => Promise<Record<string, unknown>[]>;
      const paths = Object.keys(bodies);
      const out = await run(paths.map((path) => `http://127.0.0.1:${server.port}${path}`), MAX_BYTES, TOTAL_BYTES, 3, 4000, 4000, null, false);
      for (const [index, item] of out.entries()) {
        const path = paths[index] as string;
        expect({ path, page: Boolean(item["wasHtml"]) }).toEqual({ path, page: looksHtml(String(item["contentType"]), String(item["body"])) });
        expect(inTabFetchOf(item).html).toBe(looksHtml(String(item["contentType"]), String(item["body"])));
      }
      expect(out.map((item) => Boolean(item["wasHtml"]))).toEqual([true, false, true, false, true]);
    } finally {
      server.stop(true);
    }
  });

  test("the shared fetch clamps its per-address timeout and spreads the whole-command deadline over the lanes", async () => {
    const seen: unknown[][] = [];
    const page = { mainFrame: "F", call: async (_script: string, args: unknown[]) => (seen.push(args), []) } as unknown as Page;
    const short = await fetchInTab(page, ["https://a.test/"], null, 0.2, true);
    const long = await fetchInTab(page, Array.from({ length: 13 }, (_, index) => `https://a.test/${index}`), "main", 500, false, 6);
    expect(seen[0]?.slice(3)).toEqual([DEFAULT_CONCURRENCY, 1000, 1000, null, true]);
    expect(short.overall).toBe(1);
    expect(seen[1]?.slice(3)).toEqual([6, 60000, 75000, "main", false]);
    expect(long.overall).toBe(75);
  });
});
