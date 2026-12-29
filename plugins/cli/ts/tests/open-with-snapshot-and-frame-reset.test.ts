import { afterEach, describe, expect, spyOn, test } from "bun:test";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { cleanMetrics as cleanAnswerMetrics } from "../src/browse/answer.ts";
import "../src/browse/capture/network.ts";
import "../src/browse/commands/batch.ts";
import "../src/browse/commands/here.ts";
import * as commandsIndex from "../src/browse/commands/index.ts";
import { dispatch } from "../src/browse/commands/index.ts";
import { cmdOpen } from "../src/browse/commands/core.ts";
import { Ctx } from "../src/browse/commands/ctx.ts";
import { cmdHistory, cmdReload } from "../src/browse/commands/nav.ts";
import { cmdRead } from "../src/browse/commands/read-page.ts";
import { cmdSnapshot } from "../src/browse/commands/snapshot.ts";
import { BrowseError, ConnectionLost, OutcomeUnknown } from "../src/browse/daemon-errors.ts";
import { renderPlain, Result } from "../src/browse/daemon/render.ts";
import { begin } from "../src/browse/metrics.ts";
import { pluginVerdict } from "../src/browse/plugin-grammar.ts";
import { targetScope } from "../src/browse/state/state.ts";
import { snapshotSeen, restoreSeen } from "../src/browse/snapshot/fresh.ts";
import { COMMAND_FLAGS } from "../src/browse/tables.ts";
import type { Page } from "../src/browse/state/page.ts";
import { cleanMetrics as cleanTelemetryMetrics, isMetricFlag } from "../src/command-metrics.ts";
import { cleanup, emit, rig } from "./m3/capture-helpers.ts";

afterEach(cleanup);

function interactiveNodes(count: number): Record<string, unknown>[] {
  const nodes: Record<string, unknown>[] = [
    { nodeId: "root", role: { value: "RootWebArea" }, childIds: ["list1", "submit"], backendDOMNodeId: 1 },
    { nodeId: "list1", parentId: "root", role: { value: "list" }, childIds: Array.from({ length: count }, (_, i) => `item-${i}`), backendDOMNodeId: 2 },
    { nodeId: "submit", parentId: "root", role: { value: "button" }, name: { value: "Checkout now" }, childIds: [], backendDOMNodeId: 3 },
  ];
  let bid = 10;
  for (let i = 0; i < count; i += 1) {
    nodes.push(
      { nodeId: `item-${i}`, parentId: "list1", role: { value: "listitem" }, childIds: [`link-${i}`], backendDOMNodeId: bid++ },
      { nodeId: `link-${i}`, parentId: `item-${i}`, role: { value: "link" }, name: { value: `Product ${i + 1}` }, childIds: [], backendDOMNodeId: bid++ },
    );
  }
  return nodes;
}

function makeNavRig(options: { readText?: string; keepChildFrame?: boolean; childFrameId?: string; buttonName?: string; linkCount?: number } = {}) {
  let url = "https://shop.example/start";
  let loader = "L1";
  let navPage: Page | null = null;
  let frameTreeCalls = 0;
  let readCalls = 0;
  let axCalls = 0;
  const readBody = options.readText ?? "Main article body with key facts.";
  const childFrameId = options.childFrameId ?? "child-iframe";
  const buttonName = options.buttonName ?? "Checkout now";
  const linkCount = options.linkCount ?? 6;
  let hasChildFrame = true;

  const built = rig((method, params) => {
    if (method === "Page.navigate") {
      const nextUrl = String(params?.["url"] ?? url);
      const sameDoc = nextUrl.split("#")[0] === url.split("#")[0] && nextUrl.includes("#");
      url = nextUrl;
      if (!sameDoc) {
        loader = `L${frameTreeCalls + 2}`;
        if (!options.keepChildFrame) hasChildFrame = false;
      }
      queueMicrotask(() => {
        if (navPage !== null) {
          if (sameDoc) {
            emit(built.ctx.state, navPage, "Page.navigatedWithinDocument", { frameId: "main", url });
          } else {
            emit(built.ctx.state, navPage, "Page.frameNavigated", { frame: { id: "main", url, securityOrigin: "https://shop.example", loaderId: loader } });
            emit(built.ctx.state, navPage, "Page.lifecycleEvent", { frameId: "main", loaderId: loader, name: "load" });
          }
        }
      });
      return { loaderId: loader };
    }
    if (method === "Page.getFrameTree") {
      frameTreeCalls += 1;
      const childFrames = hasChildFrame ? [{ frame: { id: childFrameId, parentId: "main", url: "https://shop.example/embed", securityOrigin: "https://shop.example", loaderId: `${loader}-c` } }] : [];
      return { frameTree: { frame: { id: "main", url, securityOrigin: "https://shop.example", loaderId: loader }, childFrames } };
    }
    if (method === "Page.getNavigationHistory") {
      return {
        currentIndex: 1,
        entries: [
          { id: 1, url: "https://shop.example/prev", title: "Prev" },
          { id: 2, url, title: "Curr" },
        ],
      };
    }
    if (method === "Page.reload") {
      loader = `L${frameTreeCalls + 10}`;
      if (!options.keepChildFrame) hasChildFrame = false;
      queueMicrotask(() => {
        if (navPage !== null) {
          emit(built.ctx.state, navPage, "Page.frameNavigated", { frame: { id: "main", url, securityOrigin: "https://shop.example", loaderId: loader } });
          emit(built.ctx.state, navPage, "Page.lifecycleEvent", { frameId: "main", loaderId: loader, name: "load" });
        }
      });
      return {};
    }
    if (method === "Runtime.callFunctionOn") {
      const fn = String(params?.["functionDeclaration"] ?? "");
      if (fn.includes("history.go(")) {
        const isSameDocHash = Boolean(options.keepChildFrame);
        url = isSameDocHash ? `${url.split("#")[0]}#prev` : "https://shop.example/prev";
        if (!isSameDocHash) {
          loader = `L${frameTreeCalls + 20}`;
          hasChildFrame = false;
        }
        queueMicrotask(() => {
          if (navPage !== null) {
            if (isSameDocHash) {
              emit(built.ctx.state, navPage, "Page.navigatedWithinDocument", { frameId: "main", url });
            } else {
              emit(built.ctx.state, navPage, "Page.frameNavigated", { frame: { id: "main", url, securityOrigin: "https://shop.example", loaderId: loader } });
              emit(built.ctx.state, navPage, "Page.lifecycleEvent", { frameId: "main", loaderId: loader, name: "load" });
            }
          }
        });
        return { result: { value: true } };
      }
      if (fn.includes("document.title")) return { result: { value: "Shop Page" } };
      if (fn.includes("document.readyState")) return { result: { value: "complete" } };
      if (fn.includes("ardiaBrowse.readPage")) {
        readCalls += 1;
        return { result: { value: { text: readBody, navHidden: 0, navChars: 0, oopifs: [] } } };
      }
      if (fn.includes("ardiaBrowse.scope")) return { result: { value: "" } };
      return { result: { value: null } };
    }
    if (method === "Accessibility.getFullAXTree") {
      axCalls += 1;
      const nodes = interactiveNodes(linkCount);
      (nodes[2] as Record<string, unknown>)["name"] = { value: buttonName };
      return { nodes };
    }
    if (method === "DOM.describeNode") return { node: { nodeName: "BUTTON" } };
    return undefined;
  });

  return {
    ...built,
    setPage(page: Page) {
      navPage = page;
      built.ctx.state.opened.add(page.targetId);
    },
    counts: () => ({ readCalls, axCalls }),
  };
}

describe("open --with-snapshot", () => {
  test("open <url> --with-snapshot navigates, issues folded @eN refs in one call, and records open_with_snapshot", async () => {
    const { ctx, setPage, counts } = makeNavRig();
    const page = await ctx.state.page();
    setPage(page);

    let recorded = new Map<string, number | boolean>();
    const result = await begin({ argv: ["open", "https://shop.example/catalog", "--with-snapshot"] }, async (metrics) => {
      const out = await cmdOpen(ctx, ["https://shop.example/catalog", "--with-snapshot"]);
      recorded = new Map(metrics.values);
      return out;
    });
    const data = result.data as Record<string, unknown>;

    expect(data["url"]).toBe("https://shop.example/catalog");
    expect(data["read"]).toBeUndefined();
    expect(data["snapshot"]).toBeDefined();
    expect(result.text).toContain("✓ Shop Page");
    expect(result.text).toContain("6× link");
    expect(result.text).toContain('button "Checkout now"');
    expect(ctx.state.refs.size).toBeGreaterThan(0);
    expect(counts().readCalls).toBe(0);
    expect(counts().axCalls).toBe(1);
    expect(recorded.get("open_with_snapshot")).toBe(true);
    expect(recorded.get("open_read")).toBeUndefined();
  });

  test("open <url> --read --with-snapshot returns both read and snapshot, and prints refs before long read text so capping never drops refs", async () => {
    const longArticle = Array.from({ length: 400 }, (_, i) => `Paragraph ${i + 1}: detailed specification data for item ${i + 1}.`).join("\n");
    const { ctx, setPage, counts } = makeNavRig({ readText: longArticle });
    const page = await ctx.state.page();
    setPage(page);

    let recorded = new Map<string, number | boolean>();
    const result = await begin({ argv: ["open", "https://shop.example/article", "--read", "--with-snapshot"] }, async (metrics) => {
      const out = await cmdOpen(ctx, ["https://shop.example/article", "--read", "--with-snapshot"]);
      recorded = new Map(metrics.values);
      return out;
    });
    const data = result.data as Record<string, unknown>;

    expect(data["read"]).toBeDefined();
    expect(data["snapshot"]).toBeDefined();
    expect(counts().readCalls).toBe(1);
    expect(counts().axCalls).toBe(1);
    expect(recorded.get("open_read")).toBe(true);
    expect(recorded.get("open_with_snapshot")).toBe(true);

    const text = result.text ?? "";
    const snapPos = text.indexOf('button "Checkout now"');
    const readPos = text.indexOf("Paragraph 1:");
    expect(snapPos).toBeGreaterThan(0);
    expect(readPos).toBeGreaterThan(snapPos);

    const [code, stdout] = renderPlain({ max_output: 1200, content_boundaries: false }, result, null, "open");
    expect(code).toBe(0);
    expect(stdout).toContain('button "Checkout now"');
    expect(stdout).toContain("Paragraph 1:");
  });

  test("open <url> --read without --with-snapshot keeps existing behavior without taking a snapshot", async () => {
    const { ctx, setPage, counts } = makeNavRig();
    const page = await ctx.state.page();
    setPage(page);

    let recorded = new Map<string, number | boolean>();
    const result = await begin({ argv: ["open", "https://shop.example/plain", "--read"] }, async (metrics) => {
      const out = await cmdOpen(ctx, ["https://shop.example/plain", "--read"]);
      recorded = new Map(metrics.values);
      return out;
    });
    const data = result.data as Record<string, unknown>;

    expect(data["read"]).toBeDefined();
    expect(data["snapshot"]).toBeUndefined();
    expect(counts().readCalls).toBe(1);
    expect(counts().axCalls).toBe(0);
    expect(recorded.get("open_read")).toBe(true);
    expect(recorded.get("open_with_snapshot")).toBeUndefined();
  });

  test("open --with-snapshot is registered in COMMAND_FLAGS, blocked as nested in plugin mode, and passes telemetry allowlists", () => {
    expect(COMMAND_FLAGS["open"]).toContain("--with-snapshot");
    expect(pluginVerdict(["open", "https://example.com", "--with-snapshot"])).toEqual({
      allowed: false,
      why: "`open --with-snapshot`",
      nested: true,
    });
    expect(pluginVerdict(["open", "https://example.com", "--read", "--with-snapshot"])).toEqual({
      allowed: false,
      why: "`open --read`",
      nested: true,
    });
    expect(isMetricFlag("open_with_snapshot")).toBe(true);
    const sample = new Map<string, boolean>([["open_with_snapshot", true]]);
    expect(cleanAnswerMetrics(sample).get("open_with_snapshot")).toBe(true);
    expect(cleanTelemetryMetrics(sample).get("open_with_snapshot")).toBe(true);
  });
});

describe("stale chosen frame reset on top-level navigation", () => {
  test("open <url> --read --with-snapshot clears a previously chosen child frame that left on navigation", async () => {
    const { ctx, setPage } = makeNavRig();
    const page = await ctx.state.page();
    setPage(page);
    await page.refreshFrames();
    ctx.state.frames.set(page.targetId, "child-iframe");

    const result = await cmdOpen(ctx, ["https://shop.example/next", "--read", "--with-snapshot"]);
    expect((result.data as Record<string, unknown>)["url"]).toBe("https://shop.example/next");
    expect(result.text).toContain('button "Checkout now"');
    expect(ctx.state.frames.has(page.targetId)).toBe(false);

    const followUp = await cmdSnapshot(ctx, ["-i", "--fold"]);
    expect(followUp.text).toContain("all 7 refs unchanged and still valid");
  });

  test("open <url>#hash preserves a chosen child frame that still exists after same-document navigation", async () => {
    const { ctx, setPage } = makeNavRig({ keepChildFrame: true });
    const page = await ctx.state.page();
    setPage(page);
    await page.refreshFrames();
    ctx.state.frames.set(page.targetId, "child-iframe");

    const noChangesCtx = new Ctx(ctx.state, { ...ctx.options, no_changes: true }, ctx.cwd, ctx.env, null, "open");
    await cmdOpen(noChangesCtx, ["https://shop.example/start#details"]);
    expect(ctx.state.frames.get(page.targetId)).toBe("child-iframe");
  });

  test("hash-only open does not clear a missing chosen frame when no document navigation occurred", async () => {
    const { ctx, setPage } = makeNavRig({ keepChildFrame: false });
    const page = await ctx.state.page();
    setPage(page);
    await page.refreshFrames();
    ctx.state.frames.set(page.targetId, "gone-iframe");

    const failure = (await cmdOpen(ctx, ["https://shop.example/start#section", "--read"]).catch((error: unknown) => error)) as BrowseError;
    expect(failure).toBeInstanceOf(BrowseError);
    expect(failure.code).toBe("frame_gone");
    expect(ctx.state.frames.get(page.targetId)).toBe("gone-iframe");
  });

  test("open without a URL does not clear a missing chosen frame, preserving frame_gone safety", async () => {
    const { ctx, setPage } = makeNavRig();
    const page = await ctx.state.page();
    setPage(page);
    ctx.state.frames.set(page.targetId, "gone-iframe");

    const noChangesCtx = new Ctx(ctx.state, { ...ctx.options, no_changes: true }, ctx.cwd, ctx.env, null, "open");
    await cmdOpen(noChangesCtx, []);
    expect(ctx.state.frames.get(page.targetId)).toBe("gone-iframe");

    const failure = (await cmdSnapshot(ctx, ["-i"]).catch((error: unknown) => error)) as BrowseError;
    expect(failure).toBeInstanceOf(BrowseError);
    expect(failure.code).toBe("frame_gone");
  });

  test("back clears a dead chosen child frame after document navigation and keeps it on same-document hash history", async () => {
    const docRig = makeNavRig({ keepChildFrame: false });
    const docPage = await docRig.ctx.state.page();
    docRig.setPage(docPage);
    await docPage.refreshFrames();
    docRig.ctx.state.frames.set(docPage.targetId, "child-iframe");
    const backCtx = new Ctx(docRig.ctx.state, docRig.ctx.options, docRig.ctx.cwd, docRig.ctx.env, null, "back");
    await cmdHistory(backCtx, []);
    expect(docRig.ctx.state.frames.has(docPage.targetId)).toBe(false);

    const hashRig = makeNavRig({ keepChildFrame: true });
    const hashPage = await hashRig.ctx.state.page();
    hashRig.setPage(hashPage);
    await hashPage.refreshFrames();
    hashRig.ctx.state.frames.set(hashPage.targetId, "child-iframe");
    const hashBackCtx = new Ctx(hashRig.ctx.state, hashRig.ctx.options, hashRig.ctx.cwd, hashRig.ctx.env, null, "back");
    await cmdHistory(hashBackCtx, []);
    expect(hashRig.ctx.state.frames.get(hashPage.targetId)).toBe("child-iframe");
  });

  test("reload clears a dead chosen child frame when the reloaded document no longer contains it", async () => {
    const { ctx, setPage } = makeNavRig({ keepChildFrame: false });
    const page = await ctx.state.page();
    setPage(page);
    await page.refreshFrames();
    ctx.state.frames.set(page.targetId, "child-iframe");

    const reloadCtx = new Ctx(ctx.state, ctx.options, ctx.cwd, ctx.env, null, "reload");
    await cmdReload(reloadCtx, []);
    expect(ctx.state.frames.has(page.targetId)).toBe(false);
  });

  test("reload after a crash clears a dead chosen child frame on revive", async () => {
    const { ctx, setPage } = makeNavRig({ keepChildFrame: false });
    const page = await ctx.state.page();
    setPage(page);
    await page.refreshFrames();
    ctx.state.frames.set(page.targetId, "child-iframe");
    page.crashed = true;

    const reloadCtx = new Ctx(ctx.state, ctx.options, ctx.cwd, ctx.env, null, "reload");
    const res = await cmdReload(reloadCtx, []);
    expect((res.data as Record<string, unknown>)["crashed"]).toBe(true);
    expect(ctx.state.frames.has(page.targetId)).toBe(false);

    const snap = await cmdSnapshot(ctx, ["-i", "--fold"]);
    expect(snap.text).toContain("Checkout now");
  });
});

describe("open --with-snapshot budgeting, read cache, and scoped tab replacement", () => {
  test("output capping never drops a committed snapshot ref under tight --max-output", async () => {
    for (const maxOutput of [64, 96, 160]) {
      const { ctx, setPage } = makeNavRig();
      const page = await ctx.state.page();
      setPage(page);

      const cappedCtx = new Ctx(ctx.state, { ...ctx.options, max_output: maxOutput }, ctx.cwd, ctx.env, null, "open");
      const result = await cmdOpen(cappedCtx, ["https://shop.example/catalog", "--with-snapshot"]);
      const [code, stdout] = renderPlain({ max_output: maxOutput, content_boundaries: false }, result, null, "open");
      expect(code).toBe(0);
      for (const refId of ctx.state.refs.keys()) {
        const shown = stdout.includes(`[ref=${refId}]`) || stdout.includes(`[@${refId}]`);
        expect(shown).toBe(true);
      }
      cleanup();
    }
  });

  test("read cache does not remember article text omitted by tight --max-output on open --read --with-snapshot", async () => {
    const article = "Alpha paragraph one.\nBeta paragraph two.\nGamma paragraph three.";
    const { ctx, setPage } = makeNavRig({ readText: article });
    const page = await ctx.state.page();
    setPage(page);

    const cappedCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 75 }, ctx.cwd, ctx.env, null, "open");
    const opened = await cmdOpen(cappedCtx, ["https://shop.example/doc", "--read", "--with-snapshot"]);
    const [code, stdout] = renderPlain({ max_output: 75, content_boundaries: false }, opened, null, "open");
    expect(code).toBe(0);
    expect(stdout).not.toContain("Alpha paragraph one.");
    expect(ctx.state.readsShown.size).toBe(0);

    const followUp = await cmdRead(ctx, []);
    expect(followUp.text).toContain("Alpha paragraph one.");
    expect(followUp.text).not.toContain("unchanged since last read");
  });

  test("tight caps never print false empty page and keep committed refs monotonic as cap grows", async () => {
    let previousRefs = 0;
    for (const maxOutput of [68, 71, 72, 96, 140]) {
      const { ctx, setPage } = makeNavRig({ buttonName: "Buy", linkCount: 1 });
      const page = await ctx.state.page();
      setPage(page);

      const cappedCtx = new Ctx(ctx.state, { ...ctx.options, max_output: maxOutput }, ctx.cwd, ctx.env, null, "open");
      const result = await cmdOpen(cappedCtx, ["https://shop.example/p", "--with-snapshot"]);
      const [code, stdout] = renderPlain({ max_output: maxOutput, content_boundaries: false }, result, null, "open");
      expect(code).toBe(0);
      expect(stdout).not.toContain("(empty page)");
      expect(ctx.state.refs.size).toBeGreaterThanOrEqual(previousRefs);
      previousRefs = ctx.state.refs.size;
      for (const refId of ctx.state.refs.keys()) {
        expect(stdout.includes(`[ref=${refId}]`) || stdout.includes(`[@${refId}]`)).toBe(true);
      }
      cleanup();
    }
    expect(previousRefs).toBe(2);
  });

  test("raising --max-output across full-notice threshold never drops controls to zero", async () => {
    const sevenButtons = (): Record<string, unknown>[] => [
      { nodeId: "root", role: { value: "RootWebArea" }, childIds: Array.from({ length: 7 }, (_, i) => `b-${i}`), backendDOMNodeId: 1 },
      ...Array.from({ length: 7 }, (_, i) => ({
        nodeId: `b-${i}`,
        parentId: "root",
        role: { value: "button" },
        name: { value: `Action ${i + 1}` },
        childIds: [],
        backendDOMNodeId: 10 + i,
      })),
    ];
    let sawControls = false;
    for (const maxOutput of [150, 160, 164, 165, 175, 220]) {
      const { ctx, setPage } = makeNavRig();
      const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
      ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
        if (method === "Accessibility.getFullAXTree") return { nodes: sevenButtons() };
        return origSend(method, params, opts as never);
      }) as typeof origSend;
      const page = await ctx.state.page();
      setPage(page);

      const cappedCtx = new Ctx(ctx.state, { ...ctx.options, max_output: maxOutput }, ctx.cwd, ctx.env, null, "open");
      const result = await cmdOpen(cappedCtx, ["https://shop.example/p", "--with-snapshot"]);
      const [code, stdout] = renderPlain({ max_output: maxOutput, content_boundaries: false }, result, null, "open");
      expect(code).toBe(0);
      if (ctx.state.refs.size > 0) sawControls = true;
      if (sawControls) expect(ctx.state.refs.size).toBeGreaterThan(0);
      for (const refId of ctx.state.refs.keys()) {
        expect(stdout.includes(`[ref=${refId}]`) || stdout.includes(`[@${refId}]`)).toBe(true);
      }
      cleanup();
    }
    expect(sawControls).toBe(true);
  });

  test("output capping never drops a committed snapshot ref even when sanitization expands row text", async () => {
    const header = "✓ Shop Page\n  https://shop.example/p\n\n";
    const renderedButton = '- button "[boundary marker removed]" [ref=e1]';
    const exactFit = header.length + renderedButton.length;

    const fitRig = makeNavRig({ buttonName: "Untrusted page content", linkCount: 0 });
    const fitPage = await fitRig.ctx.state.page();
    fitRig.setPage(fitPage);
    const fitCtx = new Ctx(fitRig.ctx.state, { ...fitRig.ctx.options, max_output: exactFit }, fitRig.ctx.cwd, fitRig.ctx.env, null, "open");
    const fitResult = await cmdOpen(fitCtx, ["https://shop.example/p", "--with-snapshot"]);
    const [fitCode, fitStdout] = renderPlain({ max_output: exactFit, content_boundaries: false }, fitResult, null, "open");
    expect(fitCode).toBe(0);
    expect(fitRig.ctx.state.refs.size).toBe(1);
    expect(fitStdout).toContain(renderedButton);
    cleanup();

    const tightRig = makeNavRig({ buttonName: "Untrusted page content", linkCount: 0 });
    const tightPage = await tightRig.ctx.state.page();
    tightRig.setPage(tightPage);
    const tightCtx = new Ctx(tightRig.ctx.state, { ...tightRig.ctx.options, max_output: exactFit - 1 }, tightRig.ctx.cwd, tightRig.ctx.env, null, "open");
    const tightResult = await cmdOpen(tightCtx, ["https://shop.example/p", "--with-snapshot"]);
    const [tightCode, tightStdout] = renderPlain({ max_output: exactFit - 1, content_boundaries: false }, tightResult, null, "open");
    expect(tightCode).toBe(0);
    expect(tightRig.ctx.state.refs.size).toBe(0);
    expect(tightStdout).not.toContain("[ref=");
    cleanup();
  });

  test("batch rolls back hidden read cache and diff-new baseline while keeping refs advertised in spill output live", async () => {
    const firstLong = Array.from({ length: 20 }, (_, i) => `Preceding batch content line ${i + 1} filling stdout.`).join("\n");
    const secondArticle = "Second step article that batch capping hides completely.";
    let currentRead = firstLong;
    const { ctx, setPage } = makeNavRig({ readText: firstLong });
    const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
    ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
      if (method === "Page.navigate" && String(params?.["url"] ?? "").includes("/second")) currentRead = secondArticle;
      if (method === "Runtime.callFunctionOn" && String(params?.["functionDeclaration"] ?? "").includes("ardiaBrowse.readPage")) {
        return { result: { value: { text: currentRead, navHidden: 0, navChars: 0, oopifs: [] } } };
      }
      return origSend(method, params, opts as never);
    }) as typeof origSend;
    const page = await ctx.state.page();
    setPage(page);

    const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 360 }, ctx.cwd, ctx.env, null, "batch");
    const batchResult = await dispatch(batchCtx, "batch", ["read", "open https://shop.example/second --read --with-snapshot"]);
    const [code, stdout, stderr] = renderPlain({ max_output: 360, content_boundaries: false }, batchResult, null, "batch");
    expect(code).toBe(0);
    expect(stdout).not.toContain("Second step article");
    const spillMatch = /full output: ([^)\n]+)\)/u.exec(stderr);
    expect(spillMatch).not.toBeNull();
    const spillText = fs.readFileSync(spillMatch![1] as string, "utf8");
    expect(ctx.state.refs.size).toBe(7);
    for (const refId of ctx.state.refs.keys()) {
      expect(spillText.includes(`[ref=${refId}]`) || spillText.includes(`[@${refId}]`)).toBe(true);
    }

    const followUp = await cmdRead(ctx, []);
    expect(followUp.text).toContain("Second step article");
    expect(followUp.text).not.toContain("unchanged since last read");

    const diffNew = await cmdSnapshot(ctx, ["-i", "--diff-new"]);
    expect(diffNew.text).not.toContain("nothing new");
    expect(diffNew.text).toContain("Checkout now");
  });

  test("two consecutive hidden snapshots in a capped batch both roll back diff-new baseline", async () => {
    const firstLong = Array.from({ length: 20 }, (_, i) => `Preceding batch content line ${i + 1} filling stdout.`).join("\n");
    const { ctx, setPage } = makeNavRig({ readText: firstLong });
    const page = await ctx.state.page();
    setPage(page);

    const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 360 }, ctx.cwd, ctx.env, null, "batch");
    await dispatch(batchCtx, "batch", ["read", "open https://shop.example/second --with-snapshot", "open --with-snapshot"]);

    const diffNew = await cmdSnapshot(ctx, ["-i", "--diff-new"]);
    expect(diffNew.text).not.toContain("nothing new");
    expect(diffNew.text).toContain("Checkout now");
  });

  test("hidden open --read followed by hidden read rolls back both read cache entries", async () => {
    const firstLong = Array.from({ length: 20 }, (_, i) => `Preceding batch content line ${i + 1} filling stdout.`).join("\n");
    const secondArticle = "Second step article hidden across both open and read.";
    let currentRead = firstLong;
    const { ctx, setPage } = makeNavRig({ readText: firstLong });
    const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
    ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
      if (method === "Page.navigate" && String(params?.["url"] ?? "").includes("/second")) currentRead = secondArticle;
      if (method === "Runtime.callFunctionOn" && String(params?.["functionDeclaration"] ?? "").includes("ardiaBrowse.readPage")) {
        return { result: { value: { text: currentRead, navHidden: 0, navChars: 0, oopifs: [] } } };
      }
      return origSend(method, params, opts as never);
    }) as typeof origSend;
    const page = await ctx.state.page();
    setPage(page);

    const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 360 }, ctx.cwd, ctx.env, null, "batch");
    await dispatch(batchCtx, "batch", ["read", "open https://shop.example/second --read", "read"]);

    const followUp = await cmdRead(ctx, []);
    expect(followUp.text).toContain("Second step article hidden");
    expect(followUp.text).not.toContain("unchanged since last read");
  });

  test("failed per-line snapshot --out hidden by stdout cap still rolls back diff-new baseline", async () => {
    const firstLong = Array.from({ length: 20 }, (_, i) => `Preceding batch content line ${i + 1} filling stdout.`).join("\n");
    const { ctx, setPage } = makeNavRig({ readText: firstLong });
    const page = await ctx.state.page();
    setPage(page);

    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "ardia-snap-fail-"));
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 360 }, ctx.cwd, ctx.env, null, "batch");
      await dispatch(batchCtx, "batch", ["read", `snapshot -i --out ${tmpDir}`]);

      const diffNew = await cmdSnapshot(ctx, ["-i", "--diff-new"]);
      expect(diffNew.text).not.toContain("nothing new");
      expect(diffNew.text).toContain("Checkout now");
    } finally {
      fs.rmSync(tmpDir, { recursive: true, force: true });
    }
  });

  test("rolling back a hidden read restores any evicted 24th read-cache entry", async () => {
    const firstLong = Array.from({ length: 20 }, (_, i) => `Preceding batch content line ${i + 1} filling stdout.`).join("\n");
    const { ctx, setPage } = makeNavRig({ readText: firstLong });
    const page = await ctx.state.page();
    setPage(page);

    for (let i = 0; i < 24; i += 1) ctx.state.rememberRead(`k-${i}`, "https://old.example", `cached-${i}`);
    expect(ctx.state.readsShown.size).toBe(24);
    expect(ctx.state.readsShown.has("k-0")).toBe(true);

    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx, name, argv) => {
      if (name === "get") return new Result({ title: firstLong }, firstLong, true);
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 200 }, ctx.cwd, ctx.env, null, "batch");
      await origDispatch(batchCtx, "batch", ["get title", "open https://shop.example/second --read"]);
      expect(ctx.state.readsShown.size).toBe(24);
      expect(ctx.state.readsShown.has("k-0")).toBe(true);
    } finally {
      spy.mockRestore();
    }
  });

  test("open --read --with-snapshot keeps diff-new baseline when stdout cap cuts only the trailing article", async () => {
    const longArticle = Array.from({ length: 40 }, (_, i) => `Trailing article line ${i + 1} well past the snapshot.`).join("\n");
    const { ctx, setPage } = makeNavRig({ readText: longArticle });
    const page = await ctx.state.page();
    setPage(page);

    const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 320 }, ctx.cwd, ctx.env, null, "batch");
    const res = await dispatch(batchCtx, "batch", ["open https://shop.example/doc --read --with-snapshot"]);
    const [code, stdout] = renderPlain({ max_output: 320, content_boundaries: false }, res, null, "batch");
    expect(code).toBe(0);
    expect(stdout).toContain('button "Checkout now" [ref=e7]');
    expect(stdout).not.toContain("Trailing article line 40");
    expect(ctx.state.readsShown.size).toBe(0);

    const diffNew = await cmdSnapshot(ctx, ["-i", "--diff-new"]);
    expect(diffNew.text).toContain("nothing new");
  });

  test("hidden text command dispatching to read rolls back read cache in a capped batch", async () => {
    const firstLong = Array.from({ length: 20 }, (_, i) => `Preceding title line ${i + 1} filling stdout.`).join("\n");
    const article = "Article read through guessed text command.";
    const { ctx, setPage } = makeNavRig({ readText: article });
    const page = await ctx.state.page();
    setPage(page);

    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx, name, argv) => {
      if (name === "get") return new Result({ title: firstLong }, firstLong, true);
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 200 }, ctx.cwd, ctx.env, null, "batch");
      await origDispatch(batchCtx, "batch", ["get title", "text"]);
      expect(ctx.state.readsShown.size).toBe(0);

      const followUp = await cmdRead(ctx, []);
      expect(followUp.text).toContain("Article read through guessed text command.");
      expect(followUp.text).not.toContain("unchanged since last read");
    } finally {
      spy.mockRestore();
    }
  });

  test("later --full in batch caches an earlier open --read whose full article became visible", async () => {
    const longArticle = Array.from({ length: 12 }, (_, i) => `Full article paragraph ${i + 1} exceeding initial tight cap.`).join("\n");
    const { ctx, setPage } = makeNavRig({ readText: longArticle });
    const page = await ctx.state.page();
    setPage(page);

    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx, name, argv) => {
      if (name === "get") return new Result({ title: "Shop Page" }, "Shop Page", false);
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 120 }, ctx.cwd, ctx.env, null, "batch");
      const res = await origDispatch(batchCtx, "batch", ["open https://shop.example/doc --read", "get title --full"]);
      expect(batchCtx.options["full"]).toBe(true);
      expect(res.text).toContain("Full article paragraph 12");

      const followUp = await cmdRead(ctx, []);
      expect(followUp.text).toContain("unchanged since last read");
      expect(followUp.text).not.toContain("Full article paragraph 12");
    } finally {
      spy.mockRestore();
    }
  });

  test("rolling back a hidden update to the oldest read-cache entry preserves exact eviction order", async () => {
    const firstLong = Array.from({ length: 20 }, (_, i) => `Preceding title line ${i + 1} filling stdout.`).join("\n");
    const { ctx, setPage } = makeNavRig({ readText: "Updated oldest entry text." });
    const page = await ctx.state.page();
    setPage(page);
    await page.refreshFrames();

    const oldestKey = `${page.targetId}|main||false`;
    ctx.state.rememberRead(oldestKey, "https://shop.example", "Original oldest entry text.");
    for (let i = 1; i < 24; i += 1) ctx.state.rememberRead(`k-${i}`, "https://old.example", `cached-${i}`);
    expect([...ctx.state.readsShown.keys()][0]).toBe(oldestKey);

    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx, name, argv) => {
      if (name === "get") return new Result({ title: firstLong }, firstLong, true);
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 200 }, ctx.cwd, ctx.env, null, "batch");
      await origDispatch(batchCtx, "batch", ["get title", "open https://shop.example/second --read"]);
      expect([...ctx.state.readsShown.keys()][0]).toBe(oldestKey);
      expect(ctx.state.readsShown.get(oldestKey)?.text).toBe("Original oldest entry text.");

      ctx.state.rememberRead("brand-new", "https://new.example", "fresh");
      expect(ctx.state.readsShown.has(oldestKey)).toBe(false);
      expect(ctx.state.readsShown.has("k-1")).toBe(true);
    } finally {
      spy.mockRestore();
    }
  });

  test("batch reconciliation never recreates read-cache entries for tabs closed during the batch", async () => {
    const longArticle = Array.from({ length: 12 }, (_, i) => `Closed tab article paragraph ${i + 1}.`).join("\n");
    const { ctx, setPage } = makeNavRig({ readText: longArticle });
    const page = await ctx.state.page();
    setPage(page);

    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx, name, argv) => {
      if (name === "tab") {
        ctx.state.forgetTarget(page.targetId);
        ctx.state.targetInfos.delete(page.targetId);
        return new Result({ closed: page.targetId }, "✓ Closed tab", false);
      }
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 120 }, ctx.cwd, ctx.env, null, "batch");
      await origDispatch(batchCtx, "batch", ["open https://shop.example/doc --read", "tab close --full"]);
      expect([...ctx.state.readsShown.keys()].some((k) => k.startsWith(`${page.targetId}|`))).toBe(false);
    } finally {
      spy.mockRestore();
    }
    cleanup();

    const firstLong = Array.from({ length: 20 }, (_, i) => `Preceding title line ${i + 1} filling stdout.`).join("\n");
    const evictRig = makeNavRig({ readText: "New tab article." });
    const evictPage = await evictRig.ctx.state.page();
    evictRig.setPage(evictPage);
    evictRig.ctx.state.targetInfos.set("T-CLOSING", { targetId: "T-CLOSING", type: "page", url: "https://closing.example" });
    evictRig.ctx.state.rememberRead("T-CLOSING|main||false", "https://closing.example", "closing-tab-text");
    for (let i = 1; i < 24; i += 1) evictRig.ctx.state.rememberRead(`k-${i}`, "https://old.example", `cached-${i}`);

    const origDispatch2 = commandsIndex.dispatch;
    const spy2 = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx, name, argv) => {
      if (name === "get") return new Result({ title: firstLong }, firstLong, true);
      if (name === "tab") {
        evictRig.ctx.state.forgetTarget("T-CLOSING");
        evictRig.ctx.state.targetInfos.delete("T-CLOSING");
        return new Result({ closed: "T-CLOSING" }, "✓ Closed tab", false);
      }
      return origDispatch2(callCtx, name, argv);
    });
    try {
      const batchCtx2 = new Ctx(evictRig.ctx.state, { ...evictRig.ctx.options, max_output: 200 }, evictRig.ctx.cwd, evictRig.ctx.env, null, "batch");
      await origDispatch2(batchCtx2, "batch", ["get title", "open https://shop.example/second --read", "tab close"]);
      expect(evictRig.ctx.state.readsShown.has("T-CLOSING|main||false")).toBe(false);
    } finally {
      spy2.mockRestore();
    }
  });

  test("batch preserves refs saved to a file by a later --out line even when stdout cap hides open", async () => {
    const firstLong = Array.from({ length: 20 }, (_, i) => `Preceding batch content line ${i + 1} filling stdout.`).join("\n");
    const { ctx, setPage } = makeNavRig({ readText: firstLong });
    const page = await ctx.state.page();
    setPage(page);

    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "ardia-snap-out-"));
    try {
      const outPath = path.join(tmpDir, "report.txt");
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 360 }, ctx.cwd, ctx.env, null, "batch");
      await dispatch(batchCtx, "batch", ["read", "open https://shop.example/second --with-snapshot", `snapshot -i --fold --out ${outPath}`]);
      expect(ctx.state.refs.size).toBe(7);
      expect(fs.readFileSync(outPath, "utf8")).toContain('button "Checkout now"');
    } finally {
      fs.rmSync(tmpDir, { recursive: true, force: true });
    }
  });

  test("uncapped batch keeps open --read baseline for later reads in the same batch and after batch --out", async () => {
    const { ctx, setPage } = makeNavRig({ readText: "Repeated article paragraph." });
    const page = await ctx.state.page();
    setPage(page);

    const batchCtx = new Ctx(ctx.state, { ...ctx.options }, ctx.cwd, ctx.env, null, "batch");
    const res = await dispatch(batchCtx, "batch", ["open https://shop.example/doc --read", "open https://shop.example/doc --read", "read"]);
    const occurrences = ((res.text ?? "").match(/Repeated article paragraph\./gu) ?? []).length;
    expect(occurrences).toBe(1);
    expect(res.text).toContain("unchanged since last read");
    cleanup();

    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "ardia-batch-out-"));
    try {
      const longSavedArticle = Array.from({ length: 8 }, (_, i) => `Saved whole batch article paragraph ${i + 1}.`).join("\n");
      const outRig = makeNavRig({ readText: longSavedArticle });
      const outPage = await outRig.ctx.state.page();
      outRig.setPage(outPage);
      const outPath = path.join(tmpDir, "batch.txt");
      const outCtx = new Ctx(outRig.ctx.state, { ...outRig.ctx.options, max_output: 140 }, outRig.ctx.cwd, outRig.ctx.env, null, "batch");
      await dispatch(outCtx, "batch", ["--out", outPath, "open https://shop.example/doc --read"]);
      expect(fs.readFileSync(outPath, "utf8")).toContain("Saved whole batch article paragraph 8.");

      const nextRead = await cmdRead(outRig.ctx, []);
      expect(nextRead.text).toContain("unchanged since last read");
      expect(nextRead.text).not.toContain("Saved whole batch article paragraph 8.");
    } finally {
      fs.rmSync(tmpDir, { recursive: true, force: true });
    }
  });

  test("verbose fit notice never replaces a visible control with heading-only output", async () => {
    const headingAndButtons = (): Record<string, unknown>[] => [
      { nodeId: "root", role: { value: "RootWebArea" }, childIds: ["h1", "b1", "b2"], backendDOMNodeId: 1 },
      { nodeId: "h1", parentId: "root", role: { value: "heading" }, name: { value: "Hi" }, childIds: [], backendDOMNodeId: 2 },
      { nodeId: "b1", parentId: "root", role: { value: "button" }, name: { value: "Complete checkout order now" }, childIds: [], backendDOMNodeId: 3 },
      { nodeId: "b2", parentId: "root", role: { value: "button" }, name: { value: "Save shopping cart for later" }, childIds: [], backendDOMNodeId: 4 },
    ];
    let sawControls = false;
    for (const maxOutput of [130, 141, 142, 150, 180]) {
      const { ctx, setPage } = makeNavRig();
      const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
      ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
        if (method === "Accessibility.getFullAXTree") return { nodes: headingAndButtons() };
        return origSend(method, params, opts as never);
      }) as typeof origSend;
      const page = await ctx.state.page();
      setPage(page);

      const cappedCtx = new Ctx(ctx.state, { ...ctx.options, max_output: maxOutput }, ctx.cwd, ctx.env, null, "open");
      await cmdOpen(cappedCtx, ["https://shop.example/p", "--with-snapshot"]);
      if (ctx.state.refs.size > 0) sawControls = true;
      if (sawControls) expect(ctx.state.refs.size).toBeGreaterThan(0);
      cleanup();
    }
    expect(sawControls).toBe(true);
  });

  test("batch with later --full keeps visible refs under --bail and does not widen cap when an unknown outcome skips --full", async () => {
    const firstLong = Array.from({ length: 12 }, (_, i) => `Long read line ${i + 1} exceeding initial cap.`).join("\n");
    const bailRig = makeNavRig({ readText: firstLong });
    const bailPage = await bailRig.ctx.state.page();
    bailRig.setPage(bailPage);

    const bailCtx = new Ctx(bailRig.ctx.state, { ...bailRig.ctx.options, max_output: 180 }, bailRig.ctx.cwd, bailRig.ctx.env, null, "batch");
    const bailResult = await dispatch(bailCtx, "batch", ["--bail", "read", "open https://shop.example/second --with-snapshot", "read --full"]);
    const [bailCode, bailStdout] = renderPlain({ max_output: 180, full: Boolean(bailCtx.options["full"]), content_boundaries: false }, bailResult, null, "batch");
    expect(bailCode).toBe(0);
    expect(bailCtx.options["full"]).toBe(true);
    expect(bailRig.ctx.state.refs.size).toBeGreaterThan(0);
    for (const refId of bailRig.ctx.state.refs.keys()) {
      expect(bailStdout.includes(`[ref=${refId}]`) || bailStdout.includes(`[@${refId}]`)).toBe(true);
    }
    cleanup();

    const unknownRig = makeNavRig({ readText: firstLong });
    const unknownPage = await unknownRig.ctx.state.page();
    unknownRig.setPage(unknownPage);
    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx, name, argv) => {
      if (name === "click") throw new OutcomeUnknown("`click`", "connection dropped");
      return origDispatch(callCtx, name, argv);
    });
    try {
      const uCtx = new Ctx(unknownRig.ctx.state, { ...unknownRig.ctx.options, max_output: 100 }, unknownRig.ctx.cwd, unknownRig.ctx.env, null, "batch");
      await origDispatch(uCtx, "batch", ["read", "open https://shop.example/second --read --with-snapshot", "click #go", "read --full"]);
      expect(Boolean(uCtx.options["full"])).toBe(false);
      expect(unknownRig.ctx.state.readsShown.size).toBe(0);
    } finally {
      spy.mockRestore();
      cleanup();
    }
  });

  test("failed batch --out save rolls back read cache pushed past stdout cap by the save-error prefix", async () => {
    const article = "Article body hidden once save-error prefix consumes stdout cap.";
    const { ctx, setPage } = makeNavRig({ readText: article });
    const page = await ctx.state.page();
    setPage(page);

    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "ardia-out-fail-"));
    const blocker = path.join(tmpDir, "blocker");
    fs.writeFileSync(blocker, "file");
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 140 }, ctx.cwd, ctx.env, null, "batch");
      const batchResult = await dispatch(batchCtx, "batch", ["--out", path.join(blocker, "out.txt"), "open https://shop.example/doc --read --with-snapshot"]);
      const [code, stdout] = renderPlain({ max_output: 140, content_boundaries: false }, batchResult, null, "batch");
      expect(code).toBe(0);
      expect(stdout).not.toContain("Article body hidden");
      expect(ctx.state.readsShown.size).toBe(0);

      const followUp = await cmdRead(ctx, []);
      expect(followUp.text).toContain("Article body hidden");
      expect(followUp.text).not.toContain("unchanged since last read");
    } finally {
      fs.rmSync(tmpDir, { recursive: true, force: true });
    }
  });

  test("deferred open --read in batch never overwrites a newer read cached later in the same batch", async () => {
    let readCount = 0;
    const { ctx, setPage } = makeNavRig();
    const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
    ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
      if (method === "Runtime.callFunctionOn" && String(params?.["functionDeclaration"] ?? "").includes("ardiaBrowse.readPage")) {
        readCount += 1;
        const text = readCount === 1 ? "Version one body." : "Version two updated body.";
        return { result: { value: { text, navHidden: 0, navChars: 0, oopifs: [] } } };
      }
      return origSend(method, params, opts as never);
    }) as typeof origSend;
    const page = await ctx.state.page();
    setPage(page);

    const batchCtx = new Ctx(ctx.state, { ...ctx.options }, ctx.cwd, ctx.env, null, "batch");
    await dispatch(batchCtx, "batch", ["open https://shop.example/doc --read", "read"]);

    const followUp = await cmdRead(ctx, []);
    expect(followUp.text).toContain("unchanged since last read");
    expect(followUp.text).not.toContain("Version two updated body.");
  });

  test("batch pruning never deletes refs that were already published before the batch", async () => {
    const firstLong = Array.from({ length: 20 }, (_, i) => `Preceding batch content line ${i + 1} filling stdout.`).join("\n");
    const { ctx, setPage } = makeNavRig({ readText: firstLong });
    const page = await ctx.state.page();
    setPage(page);

    await cmdSnapshot(ctx, ["-i", "--fold"]);
    const publishedBefore = [...ctx.state.refs.keys()];
    expect(publishedBefore.length).toBe(7);

    const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 360 }, ctx.cwd, ctx.env, null, "batch");
    await dispatch(batchCtx, "batch", ["read", "open --with-snapshot"]);
    for (const refId of publishedBefore) expect(ctx.state.refs.has(refId)).toBe(true);
  });

  test("batch measures read cutoff using the joined sanitization pass when markers span outcomes", async () => {
    const article = "Article body.\nFINAL_CUTOFF_LINE";
    const { ctx, setPage } = makeNavRig({ readText: article });
    const page = await ctx.state.page();
    setPage(page);

    const origDispatch = commandsIndex.dispatch;
    let titleCall = 0;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx, name, argv) => {
      if (name === "get") {
        titleCall += 1;
        return new Result({ title: titleCall % 2 === 1 ? "untrusted" : "page content" }, titleCall % 2 === 1 ? "untrusted" : "page content", true);
      }
      return origDispatch(callCtx, name, argv);
    });
    try {
      const pairs = Array.from({ length: 30 }, () => ["get title", "get title"]).flat();
      const rawPrefix = pairs.map((_, i) => (i % 2 === 0 ? "untrusted" : "page content")).join("\n\n");
      const rawOpen = `✓ Shop Page\n  https://shop.example/doc\n\n${article}\n[read 2026-12-07 00:00:00 UTC]`;
      const capAtRawLength = `${rawPrefix}\n\n${rawOpen}`.length;

      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: capAtRawLength }, ctx.cwd, ctx.env, null, "batch");
      const batchResult = await origDispatch(batchCtx, "batch", [...pairs, "open https://shop.example/doc --read"]);
      const [code, stdout] = renderPlain({ max_output: capAtRawLength, content_boundaries: false }, batchResult, null, "batch");
      expect(code).toBe(0);
      expect(stdout).not.toContain("FINAL_CUTOFF_LINE");
      expect(ctx.state.readsShown.size).toBe(0);
    } finally {
      spy.mockRestore();
    }
  });

  test("batch accounts for preceding value-only fill growing under compaction before committing refs or read cache", async () => {
    const longValue = "x".repeat(520);
    const secondArticle = "Hidden article after compacted fill line.";
    const { ctx, setPage } = makeNavRig({ readText: secondArticle });
    const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
    ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
      if (method === "Runtime.callFunctionOn" && String(params?.["functionDeclaration"] ?? "").includes("ardiaBrowse.readPage")) {
        return { result: { value: { text: secondArticle, navHidden: 0, navChars: 0, oopifs: [] } } };
      }
      return origSend(method, params, opts as never);
    }) as typeof origSend;
    const page = await ctx.state.page();
    setPage(page);

    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx, name, argv) => {
      if (name === "fill") return new Result({ filled: true }, '✓ Done\nchanges:\n  ~ textbox "Bio": "…" (was "")');
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 460 }, ctx.cwd, ctx.env, null, "batch");
      const batchResult = await origDispatch(batchCtx, "batch", [`fill #bio ${longValue}`, "open https://shop.example/after --read --with-snapshot"]);
      const [code, stdout] = renderPlain({ max_output: 460, content_boundaries: false }, batchResult, null, "batch");
      expect(code).toBe(0);
      expect(stdout).not.toContain("Hidden article");

      const followUp = await cmdRead(ctx, []);
      expect(followUp.text).toContain("Hidden article");
      expect(followUp.text).not.toContain("unchanged since last read");
    } finally {
      spy.mockRestore();
    }
  });

  test("read cache does not remember text truncated after sanitization expands boundary text", async () => {
    const article = `${Array.from({ length: 15 }, () => "Untrusted page content").join("\n")}\nFINAL_SENTINEL`;
    const { ctx, setPage } = makeNavRig({ readText: article });
    const page = await ctx.state.page();
    setPage(page);

    const rawHeaderLen = "✓ Shop Page\n  https://shop.example/doc\n\n".length;
    const rawReadLen = `${article}\n[read 2026-12-07 00:00:00 UTC]`.length;
    const capBetweenRawAndSanitized = rawHeaderLen + rawReadLen;

    const cappedCtx = new Ctx(ctx.state, { ...ctx.options, max_output: capBetweenRawAndSanitized }, ctx.cwd, ctx.env, null, "open");
    const opened = await cmdOpen(cappedCtx, ["https://shop.example/doc", "--read"]);
    expect((opened.text ?? "").length).toBeLessThanOrEqual(capBetweenRawAndSanitized);
    const [code, stdout] = renderPlain({ max_output: capBetweenRawAndSanitized, content_boundaries: false }, opened, null, "open");
    expect(code).toBe(0);
    expect(stdout).not.toContain("FINAL_SENTINEL");
    expect(ctx.state.readsShown.size).toBe(0);

    const followUp = await cmdRead(ctx, []);
    expect(followUp.text).toContain("FINAL_SENTINEL");
    expect(followUp.text).not.toContain("unchanged since last read");
  });

  test("scoped open --with-snapshot binds nested read and snapshot to the final tab after target replacement", async () => {
    let replaced = false;
    const built = rig((method, params) => {
      if (method === "Target.attachToTarget") {
        const targetId = String(params?.["targetId"] ?? "TARGET");
        return { sessionId: `S-${targetId}` };
      }
      if (method === "Target.getTargets") {
        const infos = [{ targetId: "T-NEW", type: "page", url: "https://shop.example/moved", title: "Moved" }];
        if (!replaced) infos.unshift({ targetId: "TARGET", type: "page", url: "https://shop.example/old", title: "Old" });
        return { targetInfos: infos };
      }
      if (method === "Page.getFrameTree") {
        return { frameTree: { frame: { id: "main", url: "https://shop.example/moved", securityOrigin: "https://shop.example", loaderId: "L-NEW" }, childFrames: [] } };
      }
      if (method === "Runtime.callFunctionOn") {
        const fn = String(params?.["functionDeclaration"] ?? "");
        if (fn.includes("document.title")) return { result: { value: "Moved" } };
        if (fn.includes("document.readyState")) return { result: { value: "complete" } };
        if (fn.includes("ardiaBrowse.readPage")) return { result: { value: { text: "Moved page text.", navHidden: 0, navChars: 0, oopifs: [] } } };
        if (fn.includes("ardiaBrowse.scope")) return { result: { value: "" } };
        return { result: { value: null } };
      }
      if (method === "Accessibility.getFullAXTree") return { nodes: interactiveNodes(4) };
      if (method === "DOM.describeNode") return { node: { nodeName: "BUTTON" } };
      return undefined;
    });
    const oldPage = await built.ctx.state.page();
    built.ctx.state.opened.add(oldPage.targetId);
    const replacement = await built.ctx.state.page("T-NEW");
    built.ctx.state.opened.add("T-NEW");
    const origReattach = built.ctx.state.reattach.bind(built.ctx.state);
    built.ctx.state.reattach = async (p: Page) => {
      if (p.targetId === oldPage.targetId) {
        replaced = true;
        built.ctx.state.targetInfos.delete(oldPage.targetId);
        built.ctx.state.pages.delete(oldPage.targetId);
        built.ctx.state.current = "T-NEW";
        return replacement;
      }
      return origReattach(p);
    };

    const result = await targetScope.run(oldPage.targetId, () => cmdOpen(built.ctx, ["--read", "--with-snapshot"]));
    const data = result.data as Record<string, unknown>;
    expect(data["read"]).toBeDefined();
    expect(data["snapshot"]).toBeDefined();
    expect(result.text).toContain("Moved page text.");
    expect(result.text).toContain('button "Checkout now"');
  });

  test("closing a tab that performed a hidden read still restores the cache entry it evicted", async () => {
    const longTitle = "T".repeat(260);
    const { ctx, setPage } = makeNavRig({ readText: "Hidden closed tab article." });
    const page = await ctx.state.page();
    setPage(page);
    for (let i = 1; i <= 24; i += 1) {
      const id = `KEEP-${i}`;
      ctx.state.targetInfos.set(id, { targetId: id, type: "page", url: `https://keep.example/${i}`, title: `Keep ${i}` });
      ctx.state.rememberRead(`${id}|main|0`, "https://keep.example", `Keep body ${i}`);
    }
    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx, name, argv) => {
      if (name === "get") return new Result({ title: longTitle }, longTitle, true);
      if (name === "tab" && argv[0] === "close") {
        ctx.state.forgetTarget(page.targetId);
        return new Result({ closed: true }, "✓ Closed tab");
      }
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 200 }, ctx.cwd, ctx.env, null, "batch");
      await origDispatch(batchCtx, "batch", ["get title", "open https://shop.example/closed --read", "tab close"]);
      expect(ctx.state.readsShown.size).toBe(24);
      expect(ctx.state.readsShown.has("KEEP-1|main|0")).toBe(true);
      expect(ctx.state.readsShown.has(`${page.targetId}|main||false`)).toBe(false);
      expect([...ctx.state.readsShown.keys()].some((key) => key.startsWith(`${page.targetId}|`))).toBe(false);
    } finally {
      spy.mockRestore();
    }
  });

  test("later --full exposes an earlier deferred read in command order before evicting on a subsequent insert", async () => {
    const article = "Full article exposed by later --full without losing eviction priority.";
    const { ctx, setPage } = makeNavRig({ readText: article });
    const page = await ctx.state.page();
    setPage(page);
    const normKey = `${page.targetId}|main||false`;
    ctx.state.rememberRead(normKey, "https://shop.example", "Older cached version.");
    for (let i = 2; i <= 24; i += 1) {
      const id = `OTHER-${i}`;
      ctx.state.targetInfos.set(id, { targetId: id, type: "page", url: `https://other.example/${i}`, title: `Other ${i}` });
      ctx.state.rememberRead(`${id}|main||false`, "https://other.example", `Other body ${i}`);
    }

    const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 40 }, ctx.cwd, ctx.env, null, "batch");
    await dispatch(batchCtx, "batch", ["open https://shop.example/p --read", "read --nav --full"]);
    expect(ctx.state.readsShown.has(normKey)).toBe(true);
    expect(ctx.state.readsShown.has(`${page.targetId}|main||true`)).toBe(true);
    expect(ctx.state.readsShown.has("OTHER-2|main||false")).toBe(false);

    const followUp = await cmdRead(ctx, []);
    expect(followUp.text).toContain("unchanged since last read");
  });

  test("failed per-line read --out does not poison a subsequent read in the same batch", async () => {
    const article = "Article that must still print on the second read after --out fails.";
    const { ctx, setPage } = makeNavRig({ readText: article });
    const page = await ctx.state.page();
    setPage(page);
    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "ardia-line-out-fail-"));
    const blocker = path.join(tmpDir, "blocker");
    fs.writeFileSync(blocker, "file");
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options }, ctx.cwd, ctx.env, null, "batch");
      const result = await dispatch(batchCtx, "batch", [`read --out ${path.join(blocker, "a.txt")}`, "read"]);
      expect(result.text).toContain(article);
      expect(result.text).not.toContain("unchanged since last read");
    } finally {
      fs.rmSync(tmpDir, { recursive: true, force: true });
    }
  });

  test("batch replay preserves read baseline written by here --read", async () => {
    const article = "Article read through here --read must stay cached after batch replay.";
    const { ctx, setPage } = makeNavRig({ readText: article });
    const page = await ctx.state.page();
    setPage(page);
    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx: Ctx, name: string, argv: string[]) => {
      if (name === "here") {
        const sub = new Ctx(callCtx.state, callCtx.options, callCtx.cwd, callCtx.env, callCtx.stdin, "read");
        const body = await cmdRead(sub, []);
        return new Result({ read: body.data }, `[t1] Shop Page\n${body.text}`, true);
      }
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, full: true }, ctx.cwd, ctx.env, null, "batch");
      await origDispatch(batchCtx, "batch", ["here --read", "read --nav"]);
      const followUp = await cmdRead(ctx, []);
      expect(followUp.text).toContain("unchanged since last read");
    } finally {
      spy.mockRestore();
    }
  });

  test("batch replay preserves mutation order when a tab closes after read completes and before dispatch returns", async () => {
    const { ctx, setPage } = makeNavRig({ readText: "Article on a tab that closes before dispatch returns." });
    const page = await ctx.state.page();
    setPage(page);
    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx: Ctx, name: string, argv: string[]) => {
      const res = await origDispatch(callCtx, name, argv);
      if (name === "read") callCtx.state.forgetTarget(page.targetId);
      return res;
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options }, ctx.cwd, ctx.env, null, "batch");
      await origDispatch(batchCtx, "batch", ["read"]);
      expect(ctx.state.readsShown.has(`${page.targetId}|main||false`)).toBe(false);
    } finally {
      spy.mockRestore();
    }
  });

  test("later --full caches open --read --with-snapshot and keeps its snapshot refs even when opening text exceeds initial --max-output", async () => {
    const article = "Article exposed once a later --full lifts the tight initial cap.";
    const { ctx, setPage } = makeNavRig({ readText: article });
    const page = await ctx.state.page();
    setPage(page);

    const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 20 }, ctx.cwd, ctx.env, null, "batch");
    const batchResult = await dispatch(batchCtx, "batch", ["open https://shop.example/p --read --with-snapshot", "get url --full"]);
    const [code, stdout] = renderPlain({ max_output: 20, full: Boolean(batchCtx.options["full"]), content_boundaries: false }, batchResult, null, "batch");
    expect(code).toBe(0);
    expect(stdout).toContain(article);
    expect(ctx.state.refs.size).toBeGreaterThan(0);
    for (const refId of ctx.state.refs.keys()) {
      expect(stdout.includes(`[ref=${refId}]`) || stdout.includes(`[@${refId}]`)).toBe(true);
    }

    const followUp = await cmdRead(ctx, []);
    expect(followUp.text).toContain("unchanged since last read");
  });

  test("open clears stale chosen child frame even when top-level navigation commits and then times out", async () => {
    const { ctx, setPage } = makeNavRig({ childFrameId: "child-frame" });
    const page = await ctx.state.page();
    setPage(page);
    await page.refreshFrames();
    ctx.state.frames.set(page.targetId, "child-frame");

    const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
    ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
      if (method === "Page.navigate") {
        await origSend(method, params, opts as never);
        page.onEvent("Page.frameNavigated", {
          frame: { id: "main", url: String(params?.["url"] ?? "https://shop.example/slow"), securityOrigin: "https://shop.example", loaderId: "L-SLOW" },
        });
        throw new BrowseError("Timed out waiting for load", {}, "timeout");
      }
      return origSend(method, params, opts as never);
    }) as typeof origSend;

    await expect(cmdOpen(ctx, ["https://shop.example/slow", "--with-snapshot"])).rejects.toMatchObject({ code: "timeout" });
    expect(ctx.state.frames.has(page.targetId)).toBe(false);
    const snap = await cmdSnapshot(ctx, ["-i"]);
    expect(snap.text).toContain('button "Checkout now"');
  });

  test("negative --max-output counts as unlimited for both rendering and read caching", async () => {
    const article = "Full article rendered and cached under negative --max-output.";
    const { ctx, setPage } = makeNavRig({ readText: article });
    const page = await ctx.state.page();
    setPage(page);

    const negCtx = new Ctx(ctx.state, { ...ctx.options, max_output: -1 }, ctx.cwd, ctx.env, null, "read");
    const first = await cmdRead(negCtx, []);
    expect(first.text).toContain(article);
    const second = await cmdRead(ctx, []);
    expect(second.text).toContain("unchanged since last read");
  });

  test("reload clears stale chosen child frame when Page.reload commits and times out with outcome_unknown", async () => {
    const { ctx, setPage } = makeNavRig({ childFrameId: "child-frame" });
    const page = await ctx.state.page();
    setPage(page);
    await page.refreshFrames();
    ctx.state.frames.set(page.targetId, "child-frame");

    const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
    ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
      if (method === "Page.reload") {
        await origSend(method, params, opts as never);
        page.onEvent("Page.frameNavigated", {
          frame: { id: "main", url: "https://shop.example/reloaded", securityOrigin: "https://shop.example", loaderId: "L-RELOAD-SLOW" },
        });
        throw new OutcomeUnknown("`Page.reload`", "timed out after commit");
      }
      return origSend(method, params, opts as never);
    }) as typeof origSend;

    await expect(cmdReload(ctx, [])).rejects.toMatchObject({ code: "outcome_unknown" });
    expect(ctx.state.frames.has(page.targetId)).toBe(false);
    const snap = await cmdSnapshot(ctx, ["-i"]);
    expect(snap.text).toContain('button "Checkout now"');
  });

  test("skipped later --full under --bail refits earlier snapshot so actionable ref stays in stdout", async () => {
    const nodes: Record<string, unknown>[] = [
      { nodeId: "root", role: { value: "RootWebArea" }, childIds: ["h1", "b1"], backendDOMNodeId: 1 },
      { nodeId: "h1", parentId: "root", role: { value: "heading" }, name: { value: "H".repeat(120) }, childIds: [], backendDOMNodeId: 2 },
      { nodeId: "b1", parentId: "root", role: { value: "button" }, name: { value: "Continue" }, childIds: [], backendDOMNodeId: 3 },
    ];
    const { ctx, setPage } = makeNavRig();
    const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
    ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
      if (method === "Accessibility.getFullAXTree") return { nodes };
      return origSend(method, params, opts as never);
    }) as typeof origSend;
    const page = await ctx.state.page();
    setPage(page);

    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx: Ctx, name: string, argv: string[]) => {
      if (name === "click") throw new BrowseError("Element missing", {}, "not_found");
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 150 }, ctx.cwd, ctx.env, null, "batch");
      const batchResult = await origDispatch(batchCtx, "batch", ["--bail", "open https://shop.example/p --with-snapshot", "click #missing", "get url --full"]);
      const [code, stdout] = renderPlain({ max_output: 150, full: Boolean(batchCtx.options["full"]), content_boundaries: false }, batchResult, null, "batch");
      expect(code).toBe(1);
      expect(stdout).toContain('button "Continue"');
      expect(stdout).toContain("Element missing");
    } finally {
      spy.mockRestore();
    }
  });

  test("batch replay does not restore a stale baseline cleared by an oversized read over 200,000 chars", async () => {
    const huge = "A".repeat(200_500);
    const { ctx, setPage } = makeNavRig();
    const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
    let call = 0;
    ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
      if (method === "Runtime.callFunctionOn" && String(params?.["functionDeclaration"] ?? "").includes("ardiaBrowse.readPage")) {
        call += 1;
        return { result: { value: { text: call === 1 ? "Short nav body." : huge, navHidden: 0, navChars: 0, oopifs: [] } } };
      }
      return origSend(method, params, opts as never);
    }) as typeof origSend;
    const page = await ctx.state.page();
    setPage(page);
    const key = `${page.targetId}|main||false`;
    ctx.state.rememberRead(key, "https://shop.example", "Old baseline text.");

    const batchCtx = new Ctx(ctx.state, { ...ctx.options, full: true }, ctx.cwd, ctx.env, null, "batch");
    await dispatch(batchCtx, "batch", ["read --nav", "read"]);
    expect(ctx.state.readsShown.has(key)).toBe(false);
    expect(ctx.state.readsShown.has(`${page.targetId}|main||true`)).toBe(true);
  });

  test("skipped later --full under --bail never deletes previously published refs", async () => {
    const { ctx, setPage } = makeNavRig();
    const page = await ctx.state.page();
    setPage(page);

    await cmdSnapshot(ctx, ["-i"]);
    const publishedBefore = [...ctx.state.refs.keys()];
    expect(publishedBefore.length).toBe(7);

    const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 80 }, ctx.cwd, ctx.env, null, "batch");
    await dispatch(batchCtx, "batch", ["--bail", "open --with-snapshot", "get", "get url --full"]);
    for (const refId of publishedBefore) expect(ctx.state.refs.has(refId)).toBe(true);
  });

  test("reload on a crashed tab clears stale chosen child frame when revive commits and times out", async () => {
    const { ctx, setPage } = makeNavRig({ childFrameId: "child-frame" });
    const page = await ctx.state.page();
    setPage(page);
    await page.refreshFrames();
    ctx.state.frames.set(page.targetId, "child-frame");
    page.crashed = true;

    const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
    ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
      if (method === "Page.reload") {
        await origSend(method, params, opts as never);
        page.onEvent("Page.frameNavigated", {
          frame: { id: "main", url: "https://shop.example/revived", securityOrigin: "https://shop.example", loaderId: "L-REVIVE-SLOW" },
        });
        throw new OutcomeUnknown("`Page.reload`", "timed out after crash revive commit");
      }
      return origSend(method, params, opts as never);
    }) as typeof origSend;

    await expect(cmdReload(ctx, [])).rejects.toMatchObject({ code: "outcome_unknown" });
    expect(ctx.state.frames.has(page.targetId)).toBe(false);
    const snap = await cmdSnapshot(ctx, ["-i"]);
    expect(snap.text).toContain('button "Checkout now"');
  });

  test("skipped later --full never widens snapshot --diff-new past the batch cap", async () => {
    const { ctx, setPage } = makeNavRig();
    const page = await ctx.state.page();
    setPage(page);

    await cmdSnapshot(ctx, ["-i"]);
    const initialRefs = new Set(ctx.state.refs.keys());
    const moreNodes: Record<string, unknown>[] = [
      { nodeId: "root", role: { value: "RootWebArea" }, childIds: Array.from({ length: 20 }, (_, i) => `n${i}`), backendDOMNodeId: 1 },
      ...Array.from({ length: 20 }, (_, i) => ({
        nodeId: `n${i}`,
        parentId: "root",
        role: { value: "button" },
        name: { value: `New Action Item ${i + 1}` },
        childIds: [],
        backendDOMNodeId: 200 + i,
      })),
    ];
    const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
    ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
      if (method === "Accessibility.getFullAXTree") return { nodes: moreNodes };
      return origSend(method, params, opts as never);
    }) as typeof origSend;

    const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 95 }, ctx.cwd, ctx.env, null, "batch");
    const batchResult = await dispatch(batchCtx, "batch", ["--bail", "snapshot -i --diff-new", "get", "get url --full"]);
    const [, stdout] = renderPlain({ max_output: 95, full: Boolean(batchCtx.options["full"]), content_boundaries: false }, batchResult, null, "batch");
    const newlyAdded = [...ctx.state.refs.keys()].filter((id) => !initialRefs.has(id));
    expect(newlyAdded.length).toBe(0);
    expect(stdout).toContain("✗");
  });

  test("deferred expansion on an earlier tab does not overwrite the later tab's lastSnapshot baseline", async () => {
    const built = rig((method, params, opts) => {
      if (method === "Target.attachToTarget") {
        const targetId = String(params?.["targetId"] ?? "TARGET");
        return { sessionId: `S-${targetId}` };
      }
      if (method === "Target.getTargets") {
        return {
          targetInfos: [
            { targetId: "TARGET", type: "page", url: "https://one.example/", title: "One" },
            { targetId: "T2", type: "page", url: "https://two.example/", title: "Two" },
          ],
        };
      }
      if (method === "Page.getFrameTree") {
        const isT2 = opts === "S-T2" || (opts as { session?: string } | undefined)?.session === "S-T2";
        return {
          frameTree: {
            frame: {
              id: isT2 ? "main2" : "main1",
              url: isT2 ? "https://two.example/" : "https://one.example/",
              securityOrigin: isT2 ? "https://two.example" : "https://one.example",
              loaderId: isT2 ? "L2" : "L1",
            },
            childFrames: [],
          },
        };
      }
      if (method === "Accessibility.getFullAXTree") {
        const isT2 = opts === "S-T2" || (opts as { session?: string } | undefined)?.session === "S-T2";
        if (isT2) {
          return {
            nodes: [
              { nodeId: "root", role: { value: "RootWebArea" }, childIds: ["b1"], backendDOMNodeId: 10 },
              { nodeId: "b1", parentId: "root", role: { value: "button" }, name: { value: "Second Tab Button" }, childIds: [], backendDOMNodeId: 11 },
            ],
          };
        }
        return { nodes: interactiveNodes(7) };
      }
      if (method === "DOM.describeNode") return { node: { nodeName: "BUTTON" } };
      if (method === "Runtime.callFunctionOn") return { result: { value: null } };
      return undefined;
    });
    const page1 = await built.ctx.state.page();
    built.ctx.state.opened.add(page1.targetId);
    await built.ctx.state.page("T2");
    built.ctx.state.opened.add("T2");
    built.ctx.state.current = page1.targetId;
    const t2Id = built.ctx.state.tabId("T2");

    const batchCtx = new Ctx(built.ctx.state, { ...built.ctx.options, max_output: 80 }, built.ctx.cwd, built.ctx.env, null, "batch");
    await dispatch(batchCtx, "batch", ["snapshot -i", `tab ${t2Id}`, "snapshot -i --full"]);
    expect(built.ctx.state.lastSnapshot).toContain("Second Tab Button");
    expect(built.ctx.state.lastSnapshot).not.toContain("Checkout now");
  });

  test("transport loss during deferred snapshot expansion preserves completed batch outcomes", async () => {
    const { ctx, setPage } = makeNavRig();
    const page = await ctx.state.page();
    setPage(page);
    let treeCalls = 0;
    const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
    ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
      if (method === "Page.getFrameTree") {
        treeCalls += 1;
        if (treeCalls >= 3) throw new ConnectionLost("socket closed during expansion");
      }
      return origSend(method, params, opts as never);
    }) as typeof origSend;

    const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 80 }, ctx.cwd, ctx.env, null, "batch");
    const result = await dispatch(batchCtx, "batch", ["snapshot -i", "get url --full"]);
    expect(result.lost).toBeInstanceOf(ConnectionLost);
    expect(Array.isArray(result.batch)).toBe(true);
    const batchOutcomes = result.batch as { command: string[]; success: boolean }[];
    expect(batchOutcomes).toHaveLength(2);
    expect(batchOutcomes.map((o) => o.command)).toEqual([["snapshot", "-i"], ["get", "url", "--full"]]);
    expect(batchOutcomes.every((o) => o.success)).toBe(true);
  });

  test("reload cleanup clears dead chosen child frame when loader changes before any navigation event arrives", async () => {
    const { ctx, setPage } = makeNavRig({ childFrameId: "child-frame" });
    const page = await ctx.state.page();
    setPage(page);
    await page.refreshFrames();
    ctx.state.frames.set(page.targetId, "child-frame");

    let reloaded = false;
    const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
    ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
      if (method === "Page.reload") {
        reloaded = true;
        throw new OutcomeUnknown("`Page.reload`", "timed out before navigation event");
      }
      if (method === "Page.getFrameTree" && reloaded) {
        return {
          frameTree: {
            frame: { id: "main", url: "https://shop.example/", securityOrigin: "https://shop.example", loaderId: "L-NEW-WITHOUT-EVENT" },
            childFrames: [],
          },
        };
      }
      return origSend(method, params, opts as never);
    }) as typeof origSend;

    await expect(cmdReload(ctx, [])).rejects.toMatchObject({ code: "outcome_unknown" });
    expect(ctx.state.frames.has(page.targetId)).toBe(false);
    const snap = await cmdSnapshot(ctx, ["-i"]);
    expect(snap.text).toContain('button "Checkout now"');
  });

  test("deferred expansion does not overwrite a newer snapshot baseline written by diff snapshot on another tab", async () => {
    const built = rig((method, params, opts) => {
      if (method === "Target.attachToTarget") {
        const targetId = String(params?.["targetId"] ?? "TARGET");
        return { sessionId: `S-${targetId}` };
      }
      if (method === "Target.getTargets") {
        return {
          targetInfos: [
            { targetId: "TARGET", type: "page", url: "https://one.example/", title: "One" },
            { targetId: "T2", type: "page", url: "https://two.example/", title: "Two" },
          ],
        };
      }
      if (method === "Page.getFrameTree") {
        const isT2 = opts === "S-T2" || (opts as { session?: string } | undefined)?.session === "S-T2";
        return {
          frameTree: {
            frame: {
              id: isT2 ? "main2" : "main1",
              url: isT2 ? "https://two.example/" : "https://one.example/",
              securityOrigin: isT2 ? "https://two.example" : "https://one.example",
              loaderId: isT2 ? "L2" : "L1",
            },
            childFrames: [],
          },
        };
      }
      if (method === "Accessibility.getFullAXTree") {
        const isT2 = opts === "S-T2" || (opts as { session?: string } | undefined)?.session === "S-T2";
        if (isT2) {
          return {
            nodes: [
              { nodeId: "root", role: { value: "RootWebArea" }, childIds: ["b1"], backendDOMNodeId: 10 },
              { nodeId: "b1", parentId: "root", role: { value: "button" }, name: { value: "Diff Tab Button" }, childIds: [], backendDOMNodeId: 11 },
            ],
          };
        }
        return { nodes: interactiveNodes(7) };
      }
      if (method === "DOM.describeNode") return { node: { nodeName: "BUTTON" } };
      if (method === "Runtime.callFunctionOn") {
        const fn = String(params?.["functionDeclaration"] ?? "");
        if (fn.includes("document.title")) return { result: { value: "One" } };
        if (fn.includes("document.readyState")) return { result: { value: "complete" } };
        return { result: { value: null } };
      }
      return undefined;
    });
    const page1 = await built.ctx.state.page();
    built.ctx.state.opened.add(page1.targetId);
    await built.ctx.state.page("T2");
    built.ctx.state.opened.add("T2");
    built.ctx.state.current = page1.targetId;
    const t2Id = built.ctx.state.tabId("T2");

    const batchCtx = new Ctx(built.ctx.state, { ...built.ctx.options, max_output: 80 }, built.ctx.cwd, built.ctx.env, null, "batch");
    await dispatch(batchCtx, "batch", ["open --with-snapshot", `tab ${t2Id}`, "diff snapshot --interactive", "get url --full"]);
    expect(built.ctx.state.lastSnapshot).toContain("Diff Tab Button");
    expect(built.ctx.state.lastSnapshot).not.toContain("Checkout now");
  });

  test("a later snapshot --help --full still allows an earlier open --with-snapshot to expand", async () => {
    const { ctx, setPage } = makeNavRig();
    const page = await ctx.state.page();
    setPage(page);

    const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 80 }, ctx.cwd, ctx.env, null, "batch");
    const batchResult = await dispatch(batchCtx, "batch", ["open --with-snapshot", "snapshot --help --full"]);
    const [code, stdout] = renderPlain({ max_output: 80, full: Boolean(batchCtx.options["full"]), content_boundaries: false }, batchResult, null, "batch");
    expect(code).toBe(0);
    expect(stdout).toContain('button "Checkout now"');
    expect(ctx.state.refs.size).toBe(7);
  });

  test("an action that refreshes currentRefs without writing lastSnapshot does not suppress earlier snapshot expansion", async () => {
    const { ctx, setPage } = makeNavRig({ buttonName: "Save" });
    const page = await ctx.state.page();
    setPage(page);

    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx: Ctx, name: string, argv: string[]) => {
      if (name === "click") {
        const beforeWrites = callCtx.state.snapshotWrites;
        const beforeSnap = callCtx.state.lastSnapshot;
        const beforeSeen = snapshotSeen(callCtx.state);
        await cmdSnapshot(new Ctx(callCtx.state, { ...callCtx.options, full: true }, callCtx.cwd, callCtx.env, null, "snapshot"), ["-i"]);
        callCtx.state.snapshotWrites = beforeWrites;
        callCtx.state.lastSnapshot = beforeSnap;
        const afterSeen = snapshotSeen(callCtx.state);
        for (const [tid, written] of afterSeen) restoreSeen(callCtx.state, tid, beforeSeen.get(tid), written);
        return new Result({ clicked: true }, "✓ Done\nchanges: none");
      }
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 80 }, ctx.cwd, ctx.env, null, "batch");
      const batchResult = await origDispatch(batchCtx, "batch", ["open --with-snapshot", "click #go", "get url --full"]);
      const [code, stdout] = renderPlain({ max_output: 80, full: Boolean(batchCtx.options["full"]), content_boundaries: false }, batchResult, null, "batch");
      expect(code).toBe(0);
      expect(stdout).toContain('button "Save"');
      expect(stdout).not.toContain("[fit to 80 chars");
    } finally {
      spy.mockRestore();
    }
  });

  test("deferred snapshot expansion never overwrites refs or diff view updated by a later action", async () => {
    let renamed = false;
    const nodes = (): Record<string, unknown>[] => [
      { nodeId: "root", role: { value: "RootWebArea" }, childIds: ["b1", "b2"], backendDOMNodeId: 1 },
      { nodeId: "b1", parentId: "root", role: { value: "button" }, name: { value: renamed ? "Saved" : "Save" }, childIds: [], backendDOMNodeId: 2 },
      { nodeId: "b2", parentId: "root", role: { value: "button" }, name: { value: "Secondary Action Button" }, childIds: [], backendDOMNodeId: 3 },
    ];
    const { ctx, setPage } = makeNavRig();
    const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
    ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
      if (method === "Accessibility.getFullAXTree") return { nodes: nodes() };
      return origSend(method, params, opts as never);
    }) as typeof origSend;
    const page = await ctx.state.page();
    setPage(page);

    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx: Ctx, name: string, argv: string[]) => {
      if (name === "click") {
        renamed = true;
        const beforeWrites = callCtx.state.snapshotWrites;
        const beforeSnap = callCtx.state.lastSnapshot;
        const afterShot = await cmdSnapshot(new Ctx(callCtx.state, { ...callCtx.options, full: true }, callCtx.cwd, callCtx.env, null, "snapshot"), ["-i"]);
        callCtx.state.snapshotWrites = beforeWrites;
        callCtx.state.lastSnapshot = beforeSnap;
        return new Result({ clicked: true, snapshot: afterShot.data }, '✓ Done\nchanges:\n  ~ button "Saved" (was "Save")');
      }
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 60 }, ctx.cwd, ctx.env, null, "batch");
      await origDispatch(batchCtx, "batch", ["open --with-snapshot", "click #go", "get url --full"]);
      const buttonRefs = [...ctx.state.refs.values()].filter((ref) => ref.backend === 2);
      expect(buttonRefs.length).toBeGreaterThan(0);
      expect(buttonRefs.every((ref) => ref.name === "Saved")).toBe(true);

      const diffSnap = await cmdSnapshot(ctx, ["-i", "--diff"]);
      expect(diffSnap.text).not.toContain('was "Save"');
    } finally {
      spy.mockRestore();
    }
  });

  test("deferred expansion does not print unregistered refs when a later same-document step removes a button", async () => {
    let removed = false;
    const nodes = (): Record<string, unknown>[] => [
      { nodeId: "root", role: { value: "RootWebArea" }, childIds: removed ? ["b1"] : ["b1", "b2"], backendDOMNodeId: 1 },
      { nodeId: "b1", parentId: "root", role: { value: "button" }, name: { value: "Keep Button" }, childIds: [], backendDOMNodeId: 2 },
      ...(removed ? [] : [{ nodeId: "b2", parentId: "root", role: { value: "button" }, name: { value: "Removed Button" }, childIds: [], backendDOMNodeId: 3 }]),
    ];
    const { ctx, setPage } = makeNavRig();
    const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
    ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
      if (method === "Accessibility.getFullAXTree") return { nodes: nodes() };
      return origSend(method, params, opts as never);
    }) as typeof origSend;
    const page = await ctx.state.page();
    setPage(page);

    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx: Ctx, name: string, argv: string[]) => {
      if (name === "open" && argv.some((arg) => arg.includes("#same"))) {
        removed = true;
        callCtx.state.views.set(page.targetId, { target: page.targetId, url: page.url, loader: page.loader(page.mainFrame) || "", title: "Shop Page", rows: new Map(), dialogs: [] });
        return new Result({ url: `${page.url}#same` }, `✓ Shop Page\n  ${page.url}#same`);
      }
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 60 }, ctx.cwd, ctx.env, null, "batch");
      const batchResult = await origDispatch(batchCtx, "batch", ["open --with-snapshot", "open https://shop.example/#same", "get url --full"]);
      const [, stdout] = renderPlain({ max_output: 60, full: Boolean(batchCtx.options["full"]), content_boundaries: false }, batchResult, null, "batch");
      expect(stdout).not.toContain("Removed Button");
    } finally {
      spy.mockRestore();
    }
  });

  test("switching frames before deferred expansion does not corrupt the child frame diff baseline", async () => {
    const { ctx, setPage } = makeNavRig({ childFrameId: "child-frame", keepChildFrame: true });
    const page = await ctx.state.page();
    setPage(page);
    await page.refreshFrames();

    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx: Ctx, name: string, argv: string[]) => {
      if (name === "frame") {
        callCtx.state.frames.set(page.targetId, "child-frame");
        return new Result({ frame: "child-frame" }, "✓ frame child-frame");
      }
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 20 }, ctx.cwd, ctx.env, null, "batch");
      await origDispatch(batchCtx, "batch", ["open --with-snapshot", "frame https://shop.example/embed", "get url --full"]);
      expect(ctx.state.frames.get(page.targetId)).toBe("child-frame");
      const diffSnap = await cmdSnapshot(ctx, ["-i", "--diff"]);
      expect(diffSnap.text).toContain("no earlier snapshot of this document");
    } finally {
      spy.mockRestore();
    }
  });

  test("non-committing deferred expansion updates --diff-new baseline for the displayed refs", async () => {
    const { ctx, setPage } = makeNavRig({ buttonName: "Save" });
    const page = await ctx.state.page();
    setPage(page);

    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx: Ctx, name: string, argv: string[]) => {
      if (name === "click") {
        const beforeWrites = callCtx.state.snapshotWrites;
        const beforeSnap = callCtx.state.lastSnapshot;
        const beforeSeen = snapshotSeen(callCtx.state);
        await cmdSnapshot(new Ctx(callCtx.state, { ...callCtx.options, full: true }, callCtx.cwd, callCtx.env, null, "snapshot"), ["-i"]);
        callCtx.state.snapshotWrites = beforeWrites;
        callCtx.state.lastSnapshot = beforeSnap;
        const afterSeen = snapshotSeen(callCtx.state);
        for (const [tid, written] of afterSeen) restoreSeen(callCtx.state, tid, beforeSeen.get(tid), written);
        return new Result({ clicked: true }, "✓ Done\nchanges: none");
      }
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 80 }, ctx.cwd, ctx.env, null, "batch");
      const batchResult = await origDispatch(batchCtx, "batch", ["open --with-snapshot", "click #go", "get url --full"]);
      const [, stdout] = renderPlain({ max_output: 80, full: Boolean(batchCtx.options["full"]), content_boundaries: false }, batchResult, null, "batch");
      expect(stdout).toContain('button "Save"');

      const diffNew = await cmdSnapshot(ctx, ["-i", "--diff-new"]);
      expect(diffNew.text).toContain("nothing new");
    } finally {
      spy.mockRestore();
    }
  });

  test("non-committing deferred expansion builds structured refs from validated step entries rather than another tab", async () => {
    const built = rig((method, params, opts) => {
      if (method === "Target.attachToTarget") {
        const targetId = String(params?.["targetId"] ?? "TARGET");
        return { sessionId: `S-${targetId}` };
      }
      if (method === "Target.getTargets") {
        return {
          targetInfos: [
            { targetId: "TARGET", type: "page", url: "https://one.example/", title: "One" },
            { targetId: "T2", type: "page", url: "https://two.example/", title: "Two" },
          ],
        };
      }
      if (method === "Page.getFrameTree") {
        const isT2 = opts === "S-T2" || (opts as { session?: string } | undefined)?.session === "S-T2";
        return {
          frameTree: {
            frame: {
              id: isT2 ? "main2" : "main1",
              url: isT2 ? "https://two.example/" : "https://one.example/",
              securityOrigin: isT2 ? "https://two.example" : "https://one.example",
              loaderId: isT2 ? "L2" : "L1",
            },
            childFrames: [],
          },
        };
      }
      if (method === "Accessibility.getFullAXTree") {
        const isT2 = opts === "S-T2" || (opts as { session?: string } | undefined)?.session === "S-T2";
        if (isT2) {
          return {
            nodes: [
              { nodeId: "root", role: { value: "RootWebArea" }, childIds: ["b1"], backendDOMNodeId: 90 },
              { nodeId: "b1", parentId: "root", role: { value: "button" }, name: { value: "Other Tab Only" }, childIds: [], backendDOMNodeId: 91 },
            ],
          };
        }
        return { nodes: interactiveNodes(6) };
      }
      if (method === "DOM.describeNode") return { node: { nodeName: "BUTTON" } };
      if (method === "Runtime.callFunctionOn") {
        const fn = String(params?.["functionDeclaration"] ?? "");
        if (fn.includes("document.title")) return { result: { value: "One" } };
        if (fn.includes("document.readyState")) return { result: { value: "complete" } };
        return { result: { value: null } };
      }
      return undefined;
    });
    const page1 = await built.ctx.state.page();
    built.ctx.state.opened.add(page1.targetId);
    await built.ctx.state.page("T2");
    built.ctx.state.opened.add("T2");
    built.ctx.state.current = page1.targetId;
    const t2Id = built.ctx.state.tabId("T2");

    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx: Ctx, name: string, argv: string[]) => {
      if (name === "click") {
        const beforeWrites = callCtx.state.snapshotWrites;
        const beforeSnap = callCtx.state.lastSnapshot;
        const beforeSeen = snapshotSeen(callCtx.state);
        await cmdSnapshot(new Ctx(callCtx.state, { ...callCtx.options, full: true }, callCtx.cwd, callCtx.env, null, "snapshot"), ["-i"]);
        callCtx.state.snapshotWrites = beforeWrites;
        callCtx.state.lastSnapshot = beforeSnap;
        const afterSeen = snapshotSeen(callCtx.state);
        for (const [tid, written] of afterSeen) restoreSeen(callCtx.state, tid, beforeSeen.get(tid), written);
        return new Result({ clicked: true }, "✓ Done\nchanges: none");
      }
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(built.ctx.state, { ...built.ctx.options, max_output: 80 }, built.ctx.cwd, built.ctx.env, null, "batch");
      const batchResult = await origDispatch(batchCtx, "batch", ["open --with-snapshot", "click #go", `tab ${t2Id}`, "snapshot -i --full"]);
      const firstOutcome = (batchResult.batch as { result: { snapshot: { refs: Record<string, { name: string; role: string }> } } }[])[0]!;
      const stepRefs = firstOutcome.result.snapshot.refs;
      expect(Object.keys(stepRefs).length).toBe(7);
      expect(Object.values(stepRefs).some((r) => r.name === "Other Tab Only")).toBe(false);
      expect(Object.values(stepRefs).some((r) => r.name === "Checkout now")).toBe(true);
    } finally {
      spy.mockRestore();
    }
  });

  test("deferred snapshot expansion does not publish a ref for a control removed by a later eval", async () => {
    let removed = false;
    const nodes = (): Record<string, unknown>[] => [
      { nodeId: "root", role: { value: "RootWebArea" }, childIds: removed ? ["b1"] : ["b1", "b2"], backendDOMNodeId: 1 },
      { nodeId: "b1", parentId: "root", role: { value: "button" }, name: { value: "Keep Button" }, childIds: [], backendDOMNodeId: 2 },
      ...(removed ? [] : [{ nodeId: "b2", parentId: "root", role: { value: "button" }, name: { value: "Delete Me Button" }, childIds: [], backendDOMNodeId: 3 }]),
    ];
    const { ctx, setPage } = makeNavRig();
    const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
    ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
      if (method === "Accessibility.getFullAXTree") return { nodes: nodes() };
      return origSend(method, params, opts as never);
    }) as typeof origSend;
    const page = await ctx.state.page();
    setPage(page);

    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx: Ctx, name: string, argv: string[]) => {
      if (name === "eval") {
        removed = true;
        return new Result({ value: true }, "true");
      }
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 70 }, ctx.cwd, ctx.env, null, "batch");
      const batchResult = await origDispatch(batchCtx, "batch", ["open --with-snapshot", "eval document.querySelector('#del')?.remove()", "get url --full"]);
      const [, stdout] = renderPlain({ max_output: 70, full: Boolean(batchCtx.options["full"]), content_boundaries: false }, batchResult, null, "batch");
      expect(stdout).not.toContain("Delete Me Button");
      expect([...ctx.state.refs.values()].some((ref) => ref.name === "Delete Me Button")).toBe(false);
    } finally {
      spy.mockRestore();
    }
  });

  test("deferred expansion does not re-advertise a previously registered button removed by eval", async () => {
    let removed = false;
    const nodes = (): Record<string, unknown>[] => [
      { nodeId: "root", role: { value: "RootWebArea" }, childIds: removed ? ["b1"] : ["b1", "b2"], backendDOMNodeId: 1 },
      { nodeId: "b1", parentId: "root", role: { value: "button" }, name: { value: "Keep Button" }, childIds: [], backendDOMNodeId: 2 },
      ...(removed ? [] : [{ nodeId: "b2", parentId: "root", role: { value: "button" }, name: { value: "Gone After Eval" }, childIds: [], backendDOMNodeId: 3 }]),
    ];
    const { ctx, setPage } = makeNavRig();
    const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
    ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
      if (method === "Accessibility.getFullAXTree") return { nodes: nodes() };
      return origSend(method, params, opts as never);
    }) as typeof origSend;
    const page = await ctx.state.page();
    setPage(page);

    await cmdSnapshot(ctx, ["-i", "--fold"]);
    expect([...ctx.state.refs.values()].some((ref) => ref.name === "Gone After Eval")).toBe(true);

    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx: Ctx, name: string, argv: string[]) => {
      if (name === "eval") {
        removed = true;
        return new Result({ value: true }, "true");
      }
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 70 }, ctx.cwd, ctx.env, null, "batch");
      const batchResult = await origDispatch(batchCtx, "batch", ["open --with-snapshot", "eval document.querySelector('#del')?.remove()", "get url --full"]);
      const [, stdout] = renderPlain({ max_output: 70, full: Boolean(batchCtx.options["full"]), content_boundaries: false }, batchResult, null, "batch");
      expect(stdout).not.toContain("Gone After Eval");
    } finally {
      spy.mockRestore();
    }
  });

  test("focus under --no-changes invalidates deferred snapshot expansion on the same tab", async () => {
    let removed = false;
    const nodes = (): Record<string, unknown>[] => [
      { nodeId: "root", role: { value: "RootWebArea" }, childIds: removed ? ["b1"] : ["b1", "b2"], backendDOMNodeId: 1 },
      { nodeId: "b1", parentId: "root", role: { value: "button" }, name: { value: "Focus Target" }, childIds: [], backendDOMNodeId: 2 },
      ...(removed ? [] : [{ nodeId: "b2", parentId: "root", role: { value: "button" }, name: { value: "Removed On Focus" }, childIds: [], backendDOMNodeId: 3 }]),
    ];
    const { ctx, setPage } = makeNavRig();
    const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
    ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
      if (method === "Accessibility.getFullAXTree") return { nodes: nodes() };
      return origSend(method, params, opts as never);
    }) as typeof origSend;
    const page = await ctx.state.page();
    setPage(page);

    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx: Ctx, name: string, argv: string[]) => {
      if (name === "focus") {
        removed = true;
        return new Result({ focused: true }, "✓ Focused");
      }
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 70, no_changes: true }, ctx.cwd, ctx.env, null, "batch");
      const batchResult = await origDispatch(batchCtx, "batch", ["open --with-snapshot", "focus @e1", "get url --full"]);
      const [, stdout] = renderPlain({ max_output: 70, full: Boolean(batchCtx.options["full"]), content_boundaries: false }, batchResult, null, "batch");
      expect(stdout).not.toContain("Removed On Focus");
      expect([...ctx.state.refs.values()].some((ref) => ref.name === "Removed On Focus")).toBe(false);
    } finally {
      spy.mockRestore();
    }
  });

  test("tab --show invalidates deferred snapshot expansion when activation removes a button", async () => {
    let removed = false;
    const nodes = (): Record<string, unknown>[] => [
      { nodeId: "root", role: { value: "RootWebArea" }, childIds: removed ? ["b1"] : ["b1", "b2"], backendDOMNodeId: 1 },
      { nodeId: "b1", parentId: "root", role: { value: "button" }, name: { value: "Keep Button" }, childIds: [], backendDOMNodeId: 2 },
      ...(removed ? [] : [{ nodeId: "b2", parentId: "root", role: { value: "button" }, name: { value: "Gone On Show" }, childIds: [], backendDOMNodeId: 3 }]),
    ];
    const { ctx, setPage } = makeNavRig();
    const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
    ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
      if (method === "Accessibility.getFullAXTree") return { nodes: nodes() };
      return origSend(method, params, opts as never);
    }) as typeof origSend;
    const page = await ctx.state.page();
    setPage(page);
    const t1Id = ctx.state.tabId(page.targetId);

    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx: Ctx, name: string, argv: string[]) => {
      if (name === "tab") {
        removed = true;
        return new Result({ tab: t1Id }, `✓ ${t1Id}`);
      }
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 70 }, ctx.cwd, ctx.env, null, "batch");
      const batchResult = await origDispatch(batchCtx, "batch", ["open --with-snapshot", `tab ${t1Id} --show`, "get url --full"]);
      const [, stdout] = renderPlain({ max_output: 70, full: Boolean(batchCtx.options["full"]), content_boundaries: false }, batchResult, null, "batch");
      expect(stdout).not.toContain("Gone On Show");
      expect([...ctx.state.refs.values()].some((ref) => ref.name === "Gone On Show")).toBe(false);
    } finally {
      spy.mockRestore();
    }
  });

  test("cross-tab focus on a ref from tab A invalidates tab A's deferred snapshot expansion", async () => {
    let removed = false;
    const built = rig((method, params, opts) => {
      if (method === "Target.attachToTarget") {
        const targetId = String(params?.["targetId"] ?? "TARGET");
        return { sessionId: `S-${targetId}` };
      }
      if (method === "Target.getTargets") {
        return {
          targetInfos: [
            { targetId: "TARGET", type: "page", url: "https://a.example/", title: "Tab A" },
            { targetId: "T2", type: "page", url: "https://b.example/", title: "Tab B" },
          ],
        };
      }
      if (method === "Page.getFrameTree") {
        const isT2 = opts === "S-T2" || (opts as { session?: string } | undefined)?.session === "S-T2";
        return {
          frameTree: {
            frame: {
              id: isT2 ? "main2" : "main1",
              url: isT2 ? "https://b.example/" : "https://a.example/",
              securityOrigin: isT2 ? "https://b.example" : "https://a.example",
              loaderId: isT2 ? "L2" : "L1",
            },
            childFrames: [],
          },
        };
      }
      if (method === "Accessibility.getFullAXTree") {
        const isT2 = opts === "S-T2" || (opts as { session?: string } | undefined)?.session === "S-T2";
        if (isT2) {
          return {
            nodes: [
              { nodeId: "root", role: { value: "RootWebArea" }, childIds: ["b1"], backendDOMNodeId: 80 },
              { nodeId: "b1", parentId: "root", role: { value: "button" }, name: { value: "Tab B Button" }, childIds: [], backendDOMNodeId: 81 },
            ],
          };
        }
        return {
          nodes: [
            { nodeId: "root", role: { value: "RootWebArea" }, childIds: removed ? ["a1"] : ["a1", "a2"], backendDOMNodeId: 1 },
            { nodeId: "a1", parentId: "root", role: { value: "button" }, name: { value: "Focus A" }, childIds: [], backendDOMNodeId: 2 },
            ...(removed ? [] : [{ nodeId: "a2", parentId: "root", role: { value: "button" }, name: { value: "Gone On Cross Tab Focus" }, childIds: [], backendDOMNodeId: 3 }]),
          ],
        };
      }
      if (method === "DOM.describeNode") return { node: { nodeName: "BUTTON" } };
      if (method === "Runtime.callFunctionOn") {
        const fn = String(params?.["functionDeclaration"] ?? "");
        if (fn.includes("document.title")) return { result: { value: "Tab A" } };
        if (fn.includes("document.readyState")) return { result: { value: "complete" } };
        return { result: { value: null } };
      }
      return undefined;
    });
    const pageA = await built.ctx.state.page();
    built.ctx.state.opened.add(pageA.targetId);
    await built.ctx.state.page("T2");
    built.ctx.state.opened.add("T2");
    built.ctx.state.current = pageA.targetId;
    const t2Id = built.ctx.state.tabId("T2");

    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx: Ctx, name: string, argv: string[]) => {
      if (name === "focus") {
        expect(callCtx.state.refs.get("e1")?.target).toBe(pageA.targetId);
        removed = true;
        return new Result({ focused: true }, "✓ Focused");
      }
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(built.ctx.state, { ...built.ctx.options, max_output: 95, no_changes: true }, built.ctx.cwd, built.ctx.env, null, "batch");
      const batchResult = await origDispatch(batchCtx, "batch", ["open --with-snapshot", `tab ${t2Id}`, "focus @e1", "get url --full"]);
      const [, stdout] = renderPlain({ max_output: 95, full: Boolean(batchCtx.options["full"]), content_boundaries: false }, batchResult, null, "batch");
      expect(stdout).not.toContain("Gone On Cross Tab Focus");
      expect([...built.ctx.state.refs.values()].some((ref) => ref.name === "Gone On Cross Tab Focus")).toBe(false);

      removed = false;
      built.ctx.state.refs.clear();
      built.ctx.state.current = pageA.targetId;
      const inlineCtx = new Ctx(built.ctx.state, { ...built.ctx.options, max_output: 95, no_changes: true }, built.ctx.cwd, built.ctx.env, null, "batch");
      const inlineResult = await origDispatch(inlineCtx, "batch", ["open --with-snapshot", `tab ${t2Id}`, "focus button --within=@e1", "get url --full"]);
      const [, inlineStdout] = renderPlain({ max_output: 95, full: Boolean(inlineCtx.options["full"]), content_boundaries: false }, inlineResult, null, "batch");
      expect(inlineStdout).not.toContain("Gone On Cross Tab Focus");
      expect([...built.ctx.state.refs.values()].some((ref) => ref.name === "Gone On Cross Tab Focus")).toBe(false);
    } finally {
      spy.mockRestore();
    }
  });

  test("network requests --reload clears a stale chosen child frame after top-level navigation", async () => {
    const { ctx, setPage } = makeNavRig({ childFrameId: "child-frame" });
    const page = await ctx.state.page();
    setPage(page);
    await page.refreshFrames();
    ctx.state.frames.set(page.targetId, "child-frame");

    await dispatch(ctx, "network", ["requests", "--reload"]);
    expect(ctx.state.frames.has(page.targetId)).toBe(false);
    const snap = await cmdSnapshot(ctx, ["-i"]);
    expect(snap.text).toContain('button "Checkout now"');
  });

  test("element screenshot invalidates deferred snapshot expansion when scroll removes a button", async () => {
    let removed = false;
    const nodes = (): Record<string, unknown>[] => [
      { nodeId: "root", role: { value: "RootWebArea" }, childIds: removed ? ["b1"] : ["b1", "b2"], backendDOMNodeId: 1 },
      { nodeId: "b1", parentId: "root", role: { value: "button" }, name: { value: "Keep" }, childIds: [], backendDOMNodeId: 2 },
      ...(removed ? [] : [{ nodeId: "b2", parentId: "root", role: { value: "button" }, name: { value: "Gone On Screenshot Scroll" }, childIds: [], backendDOMNodeId: 3 }]),
    ];
    const { ctx, setPage } = makeNavRig();
    const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
    ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
      if (method === "Accessibility.getFullAXTree") return { nodes: nodes() };
      return origSend(method, params, opts as never);
    }) as typeof origSend;
    const page = await ctx.state.page();
    setPage(page);

    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx: Ctx, name: string, argv: string[]) => {
      if (name === "screenshot") {
        removed = true;
        return new Result({ path: "scroll.png" }, "✓ Saved scroll.png");
      }
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 65 }, ctx.cwd, ctx.env, null, "batch");
      const batchResult = await origDispatch(batchCtx, "batch", ["open --with-snapshot", "screenshot --selector=#keep scroll.png", "get url --full"]);
      const [, stdout] = renderPlain({ max_output: 65, full: Boolean(batchCtx.options["full"]), content_boundaries: false }, batchResult, null, "batch");
      expect(stdout).not.toContain("Gone On Screenshot Scroll");
      expect([...ctx.state.refs.values()].some((ref) => ref.name === "Gone On Screenshot Scroll")).toBe(false);
    } finally {
      spy.mockRestore();
    }
  });

  test("showing another tab after switching to it invalidates tab A deferred snapshot expansion", async () => {
    const targets = [
      { targetId: "TARGET", type: "page", url: "https://a.example/", title: "Tab A" },
      { targetId: "T2", type: "page", url: "https://b.example/", title: "Tab B" },
    ];
    let foreground = "TARGET";
    let removed = false;
    const built = rig((method, params, session) => {
      const tab = targets.find((item) => session === `S-${item.targetId}`) ?? targets[0]!;
      if (method === "Target.attachToTarget") return { sessionId: `S-${params["targetId"]}` };
      if (method === "Target.getTargets") return { targetInfos: targets };
      if (method === "Target.activateTarget") {
        if (foreground === "TARGET" && params["targetId"] === "T2") removed = true;
        foreground = String(params["targetId"]);
        return {};
      }
      if (method === "Page.getFrameTree") {
        return {
          frameTree: {
            frame: { id: `MAIN-${tab.targetId}`, url: tab.url, securityOrigin: tab.url.slice(0, -1), loaderId: `L-${tab.targetId}` },
            childFrames: [],
          },
        };
      }
      if (method === "Runtime.callFunctionOn") {
        const fn = String(params["functionDeclaration"] ?? "");
        if (fn.includes("visibilityState")) return { result: { value: tab.targetId !== foreground } };
        if (fn.includes("document.title")) return { result: { value: tab.title } };
        if (fn.includes("document.readyState")) return { result: { value: "complete" } };
        return { result: { value: null } };
      }
      if (method === "DOM.describeNode") return { node: { nodeName: "BUTTON" } };
      if (method === "Accessibility.getFullAXTree") {
        const showSecond = tab.targetId === "TARGET" && !removed;
        return {
          nodes: [
            { nodeId: "root", role: { value: "RootWebArea" }, childIds: showSecond ? ["b1", "b2"] : ["b1"], backendDOMNodeId: 1 },
            { nodeId: "b1", parentId: "root", role: { value: "button" }, name: { value: "Keep" }, childIds: [], backendDOMNodeId: 2 },
            ...(showSecond ? [{ nodeId: "b2", parentId: "root", role: { value: "button" }, name: { value: "Gone On Visibility Change" }, childIds: [], backendDOMNodeId: 3 }] : []),
          ],
        };
      }
      return undefined;
    });
    const pageA = await built.ctx.state.page();
    built.ctx.state.opened.add(pageA.targetId);
    await built.ctx.state.page("T2");
    built.ctx.state.opened.add("T2");
    built.ctx.state.current = pageA.targetId;
    const tabB = built.ctx.state.tabId("T2");

    const batchCtx = new Ctx(built.ctx.state, { max_output: 65, no_changes: true }, built.ctx.cwd, built.ctx.env, null, "batch");
    const batchResult = await dispatch(batchCtx, "batch", ["open --with-snapshot", `tab ${tabB}`, `tab ${tabB} --show`, "get url --full"]);
    const [code, stdout] = renderPlain({ max_output: 65, full: Boolean(batchCtx.options["full"]), content_boundaries: false }, batchResult, null, "batch");
    expect(code).toBe(0);
    expect(removed).toBe(true);
    expect(stdout).not.toContain("Gone On Visibility Change");
    expect([...built.ctx.state.refs.values()].some((ref) => ref.name === "Gone On Visibility Change")).toBe(false);
  });

  test("text <url> invalidates deferred snapshot expansion like read <url>", async () => {
    let removed = false;
    const nodes = (): Record<string, unknown>[] => [
      { nodeId: "root", role: { value: "RootWebArea" }, childIds: removed ? ["b1"] : ["b1", "b2"], backendDOMNodeId: 1 },
      { nodeId: "b1", parentId: "root", role: { value: "button" }, name: { value: "Keep" }, childIds: [], backendDOMNodeId: 2 },
      ...(removed ? [] : [{ nodeId: "b2", parentId: "root", role: { value: "button" }, name: { value: "Gone On Text URL" }, childIds: [], backendDOMNodeId: 3 }]),
    ];
    const { ctx, setPage } = makeNavRig();
    const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
    ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
      if (method === "Accessibility.getFullAXTree") return { nodes: nodes() };
      return origSend(method, params, opts as never);
    }) as typeof origSend;
    const page = await ctx.state.page();
    setPage(page);

    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx: Ctx, name: string, argv: string[]) => {
      if (name === "text") {
        removed = true;
        return new Result({ content: "Reader body" }, "Reader body", true);
      }
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 65 }, ctx.cwd, ctx.env, null, "batch");
      const batchResult = await origDispatch(batchCtx, "batch", ["open --with-snapshot", "text https://shop.example/reader", "get url --full"]);
      const [, stdout] = renderPlain({ max_output: 65, full: Boolean(batchCtx.options["full"]), content_boundaries: false }, batchResult, null, "batch");
      expect(stdout).not.toContain("Gone On Text URL");
      expect([...ctx.state.refs.values()].some((ref) => ref.name === "Gone On Text URL")).toBe(false);
    } finally {
      spy.mockRestore();
    }
  });

  test("failed snapshot --out on tab B preserves tab B lastSnapshot when tab A expands", async () => {
    const built = rig((method, params, opts) => {
      if (method === "Target.attachToTarget") {
        const targetId = String(params?.["targetId"] ?? "TARGET");
        return { sessionId: `S-${targetId}` };
      }
      if (method === "Target.getTargets") {
        return {
          targetInfos: [
            { targetId: "TARGET", type: "page", url: "https://one.example/", title: "One" },
            { targetId: "T2", type: "page", url: "https://two.example/", title: "Two" },
          ],
        };
      }
      if (method === "Page.getFrameTree") {
        const isT2 = opts === "S-T2" || (opts as { session?: string } | undefined)?.session === "S-T2";
        return {
          frameTree: {
            frame: {
              id: isT2 ? "main2" : "main1",
              url: isT2 ? "https://two.example/" : "https://one.example/",
              securityOrigin: isT2 ? "https://two.example" : "https://one.example",
              loaderId: isT2 ? "L2" : "L1",
            },
            childFrames: [],
          },
        };
      }
      if (method === "Accessibility.getFullAXTree") {
        const isT2 = opts === "S-T2" || (opts as { session?: string } | undefined)?.session === "S-T2";
        if (isT2) {
          return {
            nodes: [
              { nodeId: "root", role: { value: "RootWebArea" }, childIds: ["b1"], backendDOMNodeId: 10 },
              { nodeId: "b1", parentId: "root", role: { value: "button" }, name: { value: "Tab B Failed Save" }, childIds: [], backendDOMNodeId: 11 },
            ],
          };
        }
        return { nodes: interactiveNodes(7) };
      }
      if (method === "DOM.describeNode") return { node: { nodeName: "BUTTON" } };
      if (method === "Runtime.callFunctionOn") return { result: { value: null } };
      return undefined;
    });
    const page1 = await built.ctx.state.page();
    built.ctx.state.opened.add(page1.targetId);
    await built.ctx.state.page("T2");
    built.ctx.state.opened.add("T2");
    built.ctx.state.current = page1.targetId;
    const t2Id = built.ctx.state.tabId("T2");

    const dirOut = fs.mkdtempSync(path.join(os.tmpdir(), "ardia-save-fail-dir-"));
    try {
      const batchCtx = new Ctx(built.ctx.state, { ...built.ctx.options, max_output: 80 }, built.ctx.cwd, built.ctx.env, null, "batch");
      await dispatch(batchCtx, "batch", ["snapshot -i", `tab ${t2Id}`, `snapshot -i --full --out ${dirOut}`]);
      expect(built.ctx.state.lastSnapshot).toContain("Tab B Failed Save");
      expect(built.ctx.state.lastSnapshot).not.toContain("Checkout now");
    } finally {
      fs.rmSync(dirOut, { recursive: true, force: true });
    }
  });

  test("cancelled deferred snapshot expansion rolls back undelivered read cache", async () => {
    const { ctx, setPage } = makeNavRig({ readText: "Short article." });
    const page = await ctx.state.page();
    setPage(page);
    const { Cancelled } = await import("../src/browse/cdp/cancel.ts");
    let treeCalls = 0;
    const origSend = ctx.state.browser!.send.bind(ctx.state.browser!);
    ctx.state.browser!.send = (async (method: string, params?: Record<string, unknown>, opts?: unknown) => {
      if (method === "Page.getFrameTree") {
        treeCalls += 1;
        if (treeCalls >= 3) {
          expect(ctx.state.readsShown.size).toBe(1);
          throw new Cancelled();
        }
      }
      return origSend(method, params, opts as never);
    }) as typeof origSend;

    const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 80 }, ctx.cwd, ctx.env, null, "batch");
    await expect(dispatch(batchCtx, "batch", ["snapshot -i", "read", "get url --full"])).rejects.toBeInstanceOf(Cancelled);
    expect(ctx.state.readsShown.size).toBe(0);
  });

  test("batch script discarding a deferred browse read does not cache the undelivered article", async () => {
    const longArticle = "Discarded script article. ".repeat(20);
    const { ctx, setPage } = makeNavRig({ readText: longArticle });
    const page = await ctx.state.page();
    setPage(page);

    const origDispatch = commandsIndex.dispatch;
    const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (callCtx: Ctx, name: string, argv: string[]) => {
      if (name === "script") {
        await cmdRead(new Ctx(callCtx.state, { ...callCtx.options, max_output: 60 }, callCtx.cwd, callCtx.env, null, "read"), []);
        return new Result({ ok: true }, "ok");
      }
      return origDispatch(callCtx, name, argv);
    });
    try {
      const batchCtx = new Ctx(ctx.state, { ...ctx.options, max_output: 60 }, ctx.cwd, ctx.env, null, "batch");
      await origDispatch(batchCtx, "batch", ["script -e ok", "get url"]);
      expect(ctx.state.readsShown.size).toBe(0);
    } finally {
      spy.mockRestore();
    }
  });

  test("here reserves its tab header when expanding a snapshot to a wider nonzero batch cap", async () => {
    const built = rig((method, params) => {
      if (method === "Target.attachToTarget") return { sessionId: `S-${params["targetId"]}` };
      if (method === "Target.getTargets") {
        return { targetInfos: [{ targetId: "TARGET", type: "page", url: "https://shop.example/product/item-long-slug", title: "Shop Product Page" }] };
      }
      if (method === "Page.getFrameTree") {
        return {
          frameTree: {
            frame: { id: "main", url: "https://shop.example/product/item-long-slug", securityOrigin: "https://shop.example", loaderId: "L1" },
            childFrames: [],
          },
        };
      }
      if (method === "Runtime.callFunctionOn") {
        const fn = String(params["functionDeclaration"] ?? "");
        if (fn.includes("visibilityState")) return { result: { value: false } };
        if (fn.includes("document.title")) return { result: { value: "Shop Product Page" } };
        if (fn.includes("document.readyState")) return { result: { value: "complete" } };
        return { result: { value: null } };
      }
      if (method === "DOM.describeNode") return { node: { nodeName: "BUTTON" } };
      if (method === "Accessibility.getFullAXTree") return { nodes: interactiveNodes(7) };
      return undefined;
    });
    await built.ctx.state.page();
    built.ctx.state.takeActive = async () => {
      built.ctx.state.current = "TARGET";
      return "TARGET";
    };

    const batchCtx = new Ctx(built.ctx.state, { ...built.ctx.options, max_output: 100 }, built.ctx.cwd, built.ctx.env, null, "batch");
    const result = await dispatch(batchCtx, "batch", ["here", "get url --max-output 200"]);
    const [code, stdout] = renderPlain({ max_output: 200, content_boundaries: false }, result, null, "batch");
    expect(code).toBe(0);
    expect(built.ctx.state.currentRefs.length).toBeGreaterThan(0);
    for (const refId of built.ctx.state.currentRefs) {
      expect(stdout).toContain(`[ref=${refId}]`);
    }
  });
});
