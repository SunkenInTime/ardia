import { describe, expect, test } from "bun:test";
import { collect } from "../src/browse/snapshot/collect.ts";
import { foldLines } from "../src/browse/snapshot/fold.ts";
import { renderListed } from "../src/browse/snapshot/render.ts";
import type { Line } from "../src/browse/snapshot/take.ts";
import { buildTree, Node } from "../src/browse/snapshot/tree.ts";
import type { Page } from "../src/browse/state/page.ts";
import { State } from "../src/browse/state/state.ts";
import { ScriptRun } from "../src/browse/script/script.ts";
import type { Ctx } from "../src/browse/commands/ctx.ts";
import type { Runner } from "../src/browse/script/host.ts";

function makeNode(role: string, name: string, opts: { ref?: string | null; value?: string; props?: Record<string, unknown>; url?: string | null; children?: Node[] } = {}): Node {
  return new Node(
    role,
    name,
    opts.value ?? "",
    new Map(Object.entries(opts.props ?? {})),
    null,
    opts.children ?? [],
    opts.ref ?? null,
    null,
    opts.url ?? null,
    "main",
  );
}

describe("interactive container-grouped snapshot folding", () => {
  test("folds flattened interactive controls by shared sibling container and deduplicates repeated near labels", () => {
    const cards: Node[] = [];
    let refId = 1;
    for (let i = 1; i <= 6; i += 1) {
      const link = makeNode("link", `Widget Pro ${i}`, { ref: `e${refId++}` });
      const heading = makeNode("heading", `Widget Pro ${i}`, { ref: `e${refId++}`, props: { level: 3 }, children: [link] });
      const addBtn = makeNode("button", "Add to cart", { ref: `e${refId++}` });
      const saveBtn = makeNode("button", "Save", { ref: `e${refId++}` });
      cards.push(makeNode("article", "", { children: [heading, addBtn, saveBtn] }));
    }
    const rows: Node[] = [];
    for (let i = 1; i <= 6; i += 1) {
      const idText = makeNode("StaticText", `ORD-${1000 + i}`);
      const viewLink = makeNode("link", "View", { ref: `e${refId++}` });
      const refundBtn = makeNode("button", "Refund", { ref: `e${refId++}` });
      rows.push(
        makeNode("row", "", {
          children: [
            makeNode("cell", "", { children: [idText] }),
            makeNode("cell", "", { children: [viewLink] }),
            makeNode("cell", "", { children: [refundBtn] }),
          ],
        }),
      );
    }
    const root = makeNode("main", "", { children: [...cards, makeNode("table", "", { children: rows })] });
    const listed = renderListed([root], null, false);
    const lines: Line[] = listed.map((entry) => ({
      text: entry.text,
      level: entry.level ?? 0,
      ref: entry.ref,
      near: entry.near ?? null,
      note: entry.note ?? null,
      node: entry.node ?? null,
      tier: 1,
    }));

    const folded = foldLines(lines, false, [root]);
    const text = folded.map((l) => l.text).join("\n");
    expect(text).toContain("- 6× article [heading, heading > link, button, button]:");
    expect(text).toContain("- 6× row [link, button]:");
    expect(text.length).toBeLessThan(lines.map((l) => l.text).join("\n").length * 0.7);

    const rowFoldLine = folded.find((l) => l.text.includes("ORD-1001"));
    expect(rowFoldLine).toBeDefined();
    expect(rowFoldLine?.text.match(/ORD-1001/gu)?.length).toBe(1);

    const allBeforeRefs = lines.flatMap((l) => (l.ref ? [l.ref] : []));
    const allAfterRefs = folded.flatMap((l) => l.refs ?? (l.ref ? [l.ref] : []));
    expect(allAfterRefs).toEqual(allBeforeRefs);
  });

  test("never starts container folding midway through an article whose first span differs", () => {
    const articles: Node[] = [];
    let refId = 1;
    for (let i = 1; i <= 4; i += 1) {
      const children: Node[] = [];
      if (i === 1) children.push(makeNode("heading", "Featured", { ref: `e${refId++}`, props: { level: 3 } }));
      children.push(makeNode("button", "Buy", { ref: `e${refId++}` }));
      children.push(makeNode("button", "Save", { ref: `e${refId++}` }));
      articles.push(makeNode("article", "", { children }));
    }
    const root = makeNode("main", "", { children: articles });
    const listed = renderListed([root], null, false);
    const lines: Line[] = listed.map((entry) => ({
      text: entry.text,
      level: entry.level ?? 0,
      ref: entry.ref,
      near: entry.near ?? null,
      note: entry.note ?? null,
      node: entry.node ?? null,
      tier: 1,
    }));

    const folded = foldLines(lines, false, [root]);
    expect(folded).toEqual(lines);
  });

  test("preserves complete visible span ranges even when deep links exceed MAX_ANCESTOR_HOPS at start or end", () => {
    const wrapDeep = (leaf: Node, depth: number): Node => {
      let cur = leaf;
      for (let i = 0; i < depth; i += 1) cur = makeNode("group", `Level ${i}`, { children: [cur] });
      return cur;
    };
    const buildLines = (root: Node): Line[] =>
      renderListed([root], null, false).map((entry) => ({
        text: entry.text,
        level: entry.level ?? 0,
        ref: entry.ref,
        near: entry.near ?? null,
        note: entry.note ?? null,
        node: entry.node ?? null,
        tier: 1,
      }));

    let refId = 1;
    const leadingArticles: Node[] = [];
    for (let i = 1; i <= 4; i += 1) {
      const children: Node[] = [];
      if (i === 1) children.push(wrapDeep(makeNode("link", "Deep Start", { ref: `e${refId++}` }), 6));
      children.push(makeNode("button", "Buy", { ref: `e${refId++}` }));
      children.push(makeNode("button", "Save", { ref: `e${refId++}` }));
      leadingArticles.push(makeNode("article", "", { children }));
    }
    const leadingRoot = makeNode("main", "", { children: leadingArticles });
    const leadingLines = buildLines(leadingRoot);
    expect(foldLines(leadingLines, false, [leadingRoot])).toEqual(leadingLines);

    const trailingArticles: Node[] = [];
    for (let i = 1; i <= 4; i += 1) {
      const children: Node[] = [
        makeNode("button", "Buy", { ref: `e${refId++}` }),
        makeNode("button", "Save", { ref: `e${refId++}` }),
      ];
      if (i === 4) children.push(wrapDeep(makeNode("link", "Deep End", { ref: `e${refId++}` }), 6));
      trailingArticles.push(makeNode("article", "", { children }));
    }
    const trailingRoot = makeNode("main", "", { children: trailingArticles });
    const trailingLines = buildLines(trailingRoot);
    expect(foldLines(trailingLines, false, [trailingRoot])).toEqual(trailingLines);
  });

  test("rejecting an unprofitable run does not poison the first container of the following foldable run", () => {
    let refId = 1;
    const children: Node[] = [];
    for (let i = 1; i <= 4; i += 1) {
      children.push(makeNode("article", "", { children: [makeNode("tab", `T${i}`, { ref: `e${refId++}` })] }));
    }
    for (let i = 1; i <= 4; i += 1) {
      children.push(
        makeNode("article", "", {
          children: [
            makeNode("button", `Buy Item ${i}`, { ref: `e${refId++}` }),
            makeNode("button", `Save Item ${i}`, { ref: `e${refId++}` }),
          ],
        }),
      );
    }
    const root = makeNode("main", "", { children });
    const lines: Line[] = renderListed([root], null, false).map((entry) => ({
      text: entry.text,
      level: entry.level ?? 0,
      ref: entry.ref,
      near: entry.near ?? null,
      note: entry.note ?? null,
      node: entry.node ?? null,
      tier: 1,
    }));
    const folded = foldLines(lines, false, [root]);
    expect(folded.map((l) => l.text).join("\n")).toContain("- 4× article [button, button]:");
  });

  test("folds sibling cell containers holding multiple interactive controls", () => {
    let refId = 1;
    const cells: Node[] = [];
    for (let i = 1; i <= 4; i += 1) {
      cells.push(
        makeNode("cell", "", {
          children: [
            makeNode("link", `Open ${i}`, { ref: `e${refId++}` }),
            makeNode("button", `Edit ${i}`, { ref: `e${refId++}` }),
          ],
        }),
      );
    }
    const root = makeNode("row", "", { children: cells });
    const lines: Line[] = renderListed([root], null, false).map((entry) => ({
      text: entry.text,
      level: entry.level ?? 0,
      ref: entry.ref,
      near: entry.near ?? null,
      note: entry.note ?? null,
      node: entry.node ?? null,
      tier: 1,
    }));
    const folded = foldLines(lines, false, [root]);
    expect(folded.map((l) => l.text).join("\n")).toContain("- 4× cell [link, button]:");
  });

  test("treats adjacent disabled-summary lines as fold barriers at both start and end boundaries", () => {
    const buildLines = (root: Node): Line[] =>
      renderListed([root], null, false).map((entry) => ({
        text: entry.text,
        level: entry.level ?? 0,
        ref: entry.ref,
        near: entry.near ?? null,
        note: entry.note ?? null,
        node: entry.node ?? null,
        tier: 1,
      }));

    let refId = 1;
    const makeDisabledLinks = (prefix: string) =>
      Array.from({ length: 3 }, (_, k) =>
        makeNode("link", `${prefix} ${k + 1}`, { ref: `e${refId++}`, props: { disabled: true } }),
      );
    const makeActiveLinks = (card: number) =>
      Array.from({ length: 3 }, (_, k) =>
        makeNode("link", `Action ${card}-${k + 1}`, { ref: `e${refId++}` }),
      );

    const startArticles: Node[] = [];
    for (let i = 1; i <= 4; i += 1) {
      const children = i === 1 ? [...makeDisabledLinks("Locked"), ...makeActiveLinks(i)] : makeActiveLinks(i);
      startArticles.push(makeNode("article", "", { children }));
    }
    const startRoot = makeNode("main", "", { children: startArticles });
    const startLines = buildLines(startRoot);
    expect(startLines.some((l) => l.node === null && l.text.includes("disabled link"))).toBe(true);
    expect(foldLines(startLines, false, [startRoot])).toEqual(startLines);

    const endArticles: Node[] = [];
    for (let i = 1; i <= 4; i += 1) {
      const children = i === 4 ? [...makeActiveLinks(i), ...makeDisabledLinks("Archived")] : makeActiveLinks(i);
      endArticles.push(makeNode("article", "", { children }));
    }
    const endRoot = makeNode("main", "", { children: endArticles });
    const endLines = buildLines(endRoot);
    expect(endLines.some((l) => l.node === null && l.text.includes("disabled link"))).toBe(true);
    expect(foldLines(endLines, false, [endRoot])).toEqual(endLines);
  });

  test("folds sibling containers lifted to the accessibility tree root by buildTree", () => {
    const axNodes: Array<Record<string, unknown>> = [
      { nodeId: "root", role: { value: "RootWebArea" }, childIds: ["a1", "a2", "a3", "a4"] },
    ];
    let backend = 100;
    for (let i = 1; i <= 4; i += 1) {
      const aId = `a${i}`;
      const b1 = `b${i}_1`;
      const b2 = `b${i}_2`;
      axNodes.push({ nodeId: aId, parentId: "root", role: { value: "article" }, childIds: [b1, b2] });
      axNodes.push({ nodeId: b1, parentId: aId, role: { value: "button" }, name: { value: `Buy ${i}` }, backendDOMNodeId: backend++, childIds: [] });
      axNodes.push({ nodeId: b2, parentId: aId, role: { value: "button" }, name: { value: `Save ${i}` }, backendDOMNodeId: backend++, childIds: [] });
    }
    const roots = buildTree(axNodes);
    let refId = 1;
    for (const root of roots) {
      for (const child of root.children) child.ref = `e${refId++}`;
    }
    expect(roots.length).toBe(4);
    const lines: Line[] = renderListed(roots, null, false).map((entry) => ({
      text: entry.text,
      level: entry.level ?? 0,
      ref: entry.ref,
      near: entry.near ?? null,
      note: entry.note ?? null,
      node: entry.node ?? null,
      tier: 1,
    }));
    const folded = foldLines(lines, false, roots);
    expect(folded.map((l) => l.text).join("\n")).toContain("- 4× article [button, button]:");
  });

  test("preserves per-control near labels when a folded row references multiple distinct nearby targets", () => {
    let refId = 1;
    const articles: Node[] = [];
    const lines: Line[] = [];
    for (let i = 1; i <= 4; i += 1) {
      const edit = makeNode("button", "Edit", { ref: `e${refId++}` });
      const print = makeNode("button", "Print", { ref: `e${refId++}` });
      const del = makeNode("button", "Delete", { ref: `e${refId++}` });
      articles.push(makeNode("article", "", { children: [edit, print, del] }));
      lines.push(
        { text: `- button "Edit" [ref=${edit.ref}] (near "Section A ${i}")`, level: 0, ref: edit.ref, near: `Section A ${i}`, note: null, node: edit, tier: 1 },
        { text: `- button "Print" [ref=${print.ref}] (near "Section B ${i}")`, level: 0, ref: print.ref, near: `Section B ${i}`, note: null, node: print, tier: 1 },
        { text: `- button "Delete" [ref=${del.ref}] (near "Section A ${i}")`, level: 0, ref: del.ref, near: `Section A ${i}`, note: null, node: del, tier: 1 },
      );
    }
    const root = makeNode("main", "", { children: articles });
    const folded = foldLines(lines, false, [root]);
    const text = folded.map((l) => l.text).join("\n");
    expect(text).toContain("- 4× article [button, button, button]:");
    expect(text).toContain(`"Edit" [@e1] (near "Section A 1") | "Print" [@e2] (near "Section B 1") | "Delete" [@e3] (near "Section A 1")`);

    const quotedArticles: Node[] = [];
    const quotedLines: Line[] = [];
    for (let i = 1; i <= 4; i += 1) {
      const edit = makeNode("button", "Edit", { ref: `e${refId++}` });
      const print = makeNode("button", "Print", { ref: `e${refId++}` });
      const del = makeNode("button", "Delete", { ref: `e${refId++}` });
      quotedArticles.push(makeNode("article", "", { children: [edit, print, del] }));
      quotedLines.push(
        { text: `- button "Edit" [ref=${edit.ref}] (near "Section A ${i}")`, level: 0, ref: edit.ref, near: null, note: `near "Section A ${i}"`, node: edit, tier: 1 },
        { text: `- button "Print" [ref=${print.ref}] (near "Section \\"B\\" ${i}")`, level: 0, ref: print.ref, near: null, note: `near "Section \\"B\\" ${i}"`, node: print, tier: 1 },
        { text: `- button "Delete" [ref=${del.ref}] (near "Section A ${i}")`, level: 0, ref: del.ref, near: null, note: `near "Section A ${i}"`, node: del, tier: 1 },
      );
    }
    const quotedRoot = makeNode("main", "", { children: quotedArticles });
    const quotedText = foldLines(quotedLines, false, [quotedRoot]).map((l) => l.text).join("\n");
    expect(quotedText).toContain(`(near "Section A 1") | "Print"`);
    expect(quotedText).toContain(`"Delete" [@e15] (near "Section A 1")`);
  });

  test("groups sibling articles before legacy same-role button folding when each article holds 4 buttons", () => {
    let refId = 1;
    const articles: Node[] = [];
    for (let i = 1; i <= 4; i += 1) {
      articles.push(
        makeNode("article", "", {
          children: [
            makeNode("StaticText", `Project ${i}`),
            makeNode("button", "Open", { ref: `e${refId++}` }),
            makeNode("button", "Share", { ref: `e${refId++}` }),
            makeNode("button", "Rename", { ref: `e${refId++}` }),
            makeNode("button", "Delete", { ref: `e${refId++}` }),
          ],
        }),
      );
    }
    const root = makeNode("main", "", { children: articles });
    const lines: Line[] = renderListed([root], null, false).map((entry) => ({
      text: entry.text,
      level: entry.level ?? 0,
      ref: entry.ref,
      near: entry.near ?? null,
      note: entry.note ?? null,
      node: entry.node ?? null,
      tier: 1,
    }));
    const folded = foldLines(lines, false, [root]);
    const text = folded.map((l) => l.text).join("\n");
    expect(text).toContain("- 4× article [button, button, button, button]:");
    expect(text).not.toContain("4× button");
    expect(text.match(/Project 1/gu)?.length).toBe(1);
  });
});

describe("DOM_EPOCH_PROBE real-site stylesheet support", () => {
  test("DOM_EPOCH_PROBE hashes >512 rules, tracks imported CSSRule edits through collect(), and bypasses unreadable imports", async () => {
    const state = new State({ session: "css-cap", key: "", browseFd: null, noAutoDialog: false, pinTab: false }, () => Promise.reject(new Error("unused")));
    const importedRules = [{ cssText: ".target { display: block; }", type: 1 }];
    const importedSheet = { disabled: false, href: "https://example.test/import.css", cssRules: importedRules };
    const mainRules: Array<{ cssText: string; type?: number; styleSheet?: unknown }> = [
      { cssText: '@import url("https://example.test/import.css");', type: 3, styleSheet: importedSheet },
      ...Array.from({ length: 650 }, (_, i) => ({ cssText: `.r-${i} { margin: ${i % 4}px; }`, type: 1 })),
    ];
    const fakeDoc = {
      title: "Styled",
      activeElement: { tagName: "BODY", id: "" },
      styleSheets: [{ disabled: false, href: "https://example.test/main.css", cssRules: mainRules }],
      adoptedStyleSheets: [],
      getAnimations: () => [],
      getElementsByTagName: () => [{ localName: "div", shadowRoot: null }],
      querySelectorAll: () => [],
    };
    const fakeWin = {
      scrollX: 0,
      scrollY: 0,
      innerWidth: 1280,
      innerHeight: 800,
      addEventListener: () => {},
      removeEventListener: () => {},
    };
    class FakeMO {
      observe() {}
      disconnect() {}
    }

    let hiddenByImport = false;
    let axReads = 0;
    let capturedProbe = "";
    const runProbe = (expr: string) => {
      const fn = new Function("document", "window", "location", "MutationObserver", `return (${expr})();`) as (
        d: unknown,
        w: unknown,
        l: unknown,
        mo: unknown,
      ) => Record<string, unknown> | null;
      return fn(fakeDoc, fakeWin, { href: "https://example.test/" }, FakeMO);
    };

    const page = {
      state,
      targetId: "T-css",
      mainFrame: "F1",
      frames: new Map([["F1", { id: "F1", loader: "L1", url: "https://example.test/", origin: "https://example.test" }]]),
      frameSessions: new Map(),
      mutationEpoch: 0,
      loader: () => "L1",
      sessionFor: () => "S1",
      refreshFrames: async () => {},
      send: async (method: string) => {
        if (method === "Accessibility.getFullAXTree") {
          axReads += 1;
          const nodes: Array<Record<string, unknown>> = [
            { nodeId: "1", role: { value: "RootWebArea" }, childIds: hiddenByImport ? [] : ["2"] },
          ];
          if (!hiddenByImport) {
            nodes.push({ nodeId: "2", parentId: "1", role: { value: "button" }, name: { value: "Secret" }, backendDOMNodeId: 20, childIds: [] });
          }
          return { nodes };
        }
        return {};
      },
      call: async (expr: string) => {
        if (expr.includes("__ardiaDomEpoch")) {
          capturedProbe = expr;
          return runProbe(expr);
        }
        if (expr.includes("ardiaBrowse.clickables")) return { known: [], hints: [], fresh: 0, title: "Styled" };
        return [];
      },
      elementsFrom: async () => [],
    } as unknown as Page;

    const prevKey = (globalThis as Record<string, unknown>)["__ardiaDomEpoch"];
    try {
      delete (globalThis as Record<string, unknown>)["__ardiaDomEpoch"];
      const first = await collect(state, page, null, true, { cached: true });
      expect(axReads).toBe(1);
      expect(first.map((n) => n.name)).toEqual(["Secret"]);

      const cachedHit = await collect(state, page, null, true, { cached: true });
      expect(axReads).toBe(1);
      expect(cachedHit.map((n) => n.name)).toEqual(["Secret"]);

      importedRules[0] = { cssText: ".target { display: none; }", type: 1 };
      hiddenByImport = true;
      const afterImportEdit = await collect(state, page, null, true, { cached: true });
      expect(axReads).toBe(2);
      expect(afterImportEdit.map((n) => n.name)).toEqual([]);

      mainRules[0] = {
        cssText: '@import url("https://cdn.other.test/blocked.css");',
        type: 3,
        styleSheet: {
          disabled: false,
          href: "https://cdn.other.test/blocked.css",
          get cssRules() {
            throw new Error("SecurityError");
          },
        },
      };
      expect(runProbe(capturedProbe)).toBeNull();
    } finally {
      const active = (globalThis as Record<string, unknown>)["__ardiaDomEpoch"] as { stop?: () => void } | undefined;
      active?.stop?.();
      if (prevKey !== undefined) (globalThis as Record<string, unknown>)["__ardiaDomEpoch"] = prevKey;
    }
  });

  test("DOM_EPOCH_PROBE hashes repeated adoptedStyleSheets occurrences in cascade order", async () => {
    const state = new State({ session: "css-cascade", key: "", browseFd: null, noAutoDialog: false, pinTab: false }, () => Promise.reject(new Error("unused")));
    const showSheet = { disabled: false, href: null, cssRules: [{ cssText: ".btn { display: inline-block; }", type: 1 }] };
    const hideSheet = { disabled: false, href: null, cssRules: [{ cssText: ".btn { display: none; }", type: 1 }] };
    const fakeDoc = {
      title: "Cascade",
      activeElement: { tagName: "BODY", id: "" },
      styleSheets: [],
      adoptedStyleSheets: [showSheet, hideSheet, showSheet],
      getAnimations: () => [],
      getElementsByTagName: () => [{ localName: "div", shadowRoot: null }],
      querySelectorAll: () => [],
    };
    const fakeWin = {
      scrollX: 0,
      scrollY: 0,
      innerWidth: 1280,
      innerHeight: 800,
      addEventListener: () => {},
      removeEventListener: () => {},
    };
    class FakeMO {
      observe() {}
      disconnect() {}
    }

    let hidden = false;
    let axReads = 0;
    const page = {
      state,
      targetId: "T-cascade",
      mainFrame: "F1",
      frames: new Map([["F1", { id: "F1", loader: "L1", url: "https://example.test/", origin: "https://example.test" }]]),
      frameSessions: new Map(),
      mutationEpoch: 0,
      loader: () => "L1",
      sessionFor: () => "S1",
      refreshFrames: async () => {},
      send: async (method: string) => {
        if (method === "Accessibility.getFullAXTree") {
          axReads += 1;
          const nodes: Array<Record<string, unknown>> = [
            { nodeId: "1", role: { value: "RootWebArea" }, childIds: hidden ? [] : ["2"] },
          ];
          if (!hidden) {
            nodes.push({ nodeId: "2", parentId: "1", role: { value: "button" }, name: { value: "Visible" }, backendDOMNodeId: 21, childIds: [] });
          }
          return { nodes };
        }
        return {};
      },
      call: async (expr: string) => {
        if (expr.includes("__ardiaDomEpoch")) {
          const fn = new Function("document", "window", "location", "MutationObserver", `return (${expr})();`) as (
            d: unknown,
            w: unknown,
            l: unknown,
            mo: unknown,
          ) => Record<string, unknown> | null;
          return fn(fakeDoc, fakeWin, { href: "https://example.test/" }, FakeMO);
        }
        if (expr.includes("ardiaBrowse.clickables")) return { known: [], hints: [], fresh: 0, title: "Cascade" };
        return [];
      },
      elementsFrom: async () => [],
    } as unknown as Page;

    const prevKey = (globalThis as Record<string, unknown>)["__ardiaDomEpoch"];
    try {
      delete (globalThis as Record<string, unknown>)["__ardiaDomEpoch"];
      const first = await collect(state, page, null, true, { cached: true });
      expect(axReads).toBe(1);
      expect(first.map((n) => n.name)).toEqual(["Visible"]);

      const hit = await collect(state, page, null, true, { cached: true });
      expect(axReads).toBe(1);
      expect(hit.map((n) => n.name)).toEqual(["Visible"]);

      fakeDoc.adoptedStyleSheets = [showSheet, hideSheet, hideSheet];
      hidden = true;
      const afterCascadeChange = await collect(state, page, null, true, { cached: true });
      expect(axReads).toBe(2);
      expect(afterCascadeChange.map((n) => n.name)).toEqual([]);
    } finally {
      const active = (globalThis as Record<string, unknown>)["__ardiaDomEpoch"] as { stop?: () => void } | undefined;
      active?.stop?.();
      if (prevKey !== undefined) (globalThis as Record<string, unknown>)["__ardiaDomEpoch"] = prevKey;
    }
  });

  test("DOM_EPOCH_PROBE invalidates cache when stylesheet mediaText changes above 512 rules", async () => {
    const state = new State({ session: "css-media", key: "", browseFd: null, noAutoDialog: false, pinTab: false }, () => Promise.reject(new Error("unused")));
    const bulkRules = Array.from({ length: 513 }, (_, i) => ({ cssText: `.m-${i} { display: none; }`, type: 1 }));
    const allSheet = { disabled: false, href: null, media: { mediaText: "all" }, cssRules: bulkRules };
    const printSheet = { disabled: false, href: null, media: { mediaText: "print" }, cssRules: bulkRules };
    const fakeDoc = {
      title: "Media",
      activeElement: { tagName: "BODY", id: "" },
      styleSheets: [],
      adoptedStyleSheets: [allSheet],
      getAnimations: () => [],
      getElementsByTagName: () => [{ localName: "div", shadowRoot: null }],
      querySelectorAll: () => [],
    };
    const fakeWin = {
      scrollX: 0,
      scrollY: 0,
      innerWidth: 1280,
      innerHeight: 800,
      addEventListener: () => {},
      removeEventListener: () => {},
    };
    class FakeMO {
      observe() {}
      disconnect() {}
    }

    let visible = false;
    let axReads = 0;
    const page = {
      state,
      targetId: "T-media",
      mainFrame: "F1",
      frames: new Map([["F1", { id: "F1", loader: "L1", url: "https://example.test/", origin: "https://example.test" }]]),
      frameSessions: new Map(),
      mutationEpoch: 0,
      loader: () => "L1",
      sessionFor: () => "S1",
      refreshFrames: async () => {},
      send: async (method: string) => {
        if (method === "Accessibility.getFullAXTree") {
          axReads += 1;
          const nodes: Array<Record<string, unknown>> = [
            { nodeId: "1", role: { value: "RootWebArea" }, childIds: visible ? ["2"] : [] },
          ];
          if (visible) {
            nodes.push({ nodeId: "2", parentId: "1", role: { value: "button" }, name: { value: "Checkout" }, backendDOMNodeId: 22, childIds: [] });
          }
          return { nodes };
        }
        return {};
      },
      call: async (expr: string) => {
        if (expr.includes("__ardiaDomEpoch")) {
          const fn = new Function("document", "window", "location", "MutationObserver", `return (${expr})();`) as (
            d: unknown,
            w: unknown,
            l: unknown,
            mo: unknown,
          ) => Record<string, unknown> | null;
          return fn(fakeDoc, fakeWin, { href: "https://example.test/" }, FakeMO);
        }
        if (expr.includes("ardiaBrowse.clickables")) return { known: [], hints: [], fresh: 0, title: "Media" };
        return [];
      },
      elementsFrom: async () => [],
    } as unknown as Page;

    const prevKey = (globalThis as Record<string, unknown>)["__ardiaDomEpoch"];
    try {
      delete (globalThis as Record<string, unknown>)["__ardiaDomEpoch"];
      const first = await collect(state, page, null, true, { cached: true });
      expect(axReads).toBe(1);
      expect(first.map((n) => n.name)).toEqual([]);

      const hit = await collect(state, page, null, true, { cached: true });
      expect(axReads).toBe(1);
      expect(hit.map((n) => n.name)).toEqual([]);

      fakeDoc.adoptedStyleSheets = [printSheet];
      visible = true;
      const afterMediaChange = await collect(state, page, null, true, { cached: true });
      expect(axReads).toBe(2);
      expect(afterMediaChange.map((n) => n.name)).toEqual(["Checkout"]);
    } finally {
      const active = (globalThis as Record<string, unknown>)["__ardiaDomEpoch"] as { stop?: () => void } | undefined;
      active?.stop?.();
      if (prevKey !== undefined) (globalThis as Record<string, unknown>)["__ardiaDomEpoch"] = prevKey;
    }
  });

  test("DOM_EPOCH_PROBE invalidates cache when matchMedia result changes with CSS text constant", async () => {
    const state = new State({ session: "css-matchmedia", key: "", browseFd: null, noAutoDialog: false, pinTab: false }, () => Promise.reject(new Error("unused")));
    const darkRule = {
      cssText: "@media (prefers-color-scheme: dark) { .checkout { display: none; } }",
      type: 4,
      media: { mediaText: "(prefers-color-scheme: dark)" },
      cssRules: [{ cssText: ".checkout { display: none; }", type: 1 }],
    };
    const rules = [
      darkRule,
      ...Array.from({ length: 512 }, (_, i) => ({ cssText: `.u-${i} { margin: ${i % 4}px; }`, type: 1 })),
    ];
    let darkMode = false;
    const fakeDoc = {
      title: "Theme",
      activeElement: { tagName: "BODY", id: "" },
      styleSheets: [{ disabled: false, href: null, media: { mediaText: "all" }, cssRules: rules }],
      adoptedStyleSheets: [],
      getAnimations: () => [],
      getElementsByTagName: () => [{ localName: "div", shadowRoot: null }],
      querySelectorAll: () => [],
    };
    const fakeWin = {
      scrollX: 0,
      scrollY: 0,
      innerWidth: 1280,
      innerHeight: 800,
      matchMedia: (q: string) => ({ matches: q === "(prefers-color-scheme: dark)" ? darkMode : q === "all" }),
      addEventListener: () => {},
      removeEventListener: () => {},
    };
    class FakeMO {
      observe() {}
      disconnect() {}
    }

    let axReads = 0;
    const page = {
      state,
      targetId: "T-matchmedia",
      mainFrame: "F1",
      frames: new Map([["F1", { id: "F1", loader: "L1", url: "https://example.test/", origin: "https://example.test" }]]),
      frameSessions: new Map(),
      mutationEpoch: 0,
      loader: () => "L1",
      sessionFor: () => "S1",
      refreshFrames: async () => {},
      send: async (method: string) => {
        if (method === "Accessibility.getFullAXTree") {
          axReads += 1;
          const nodes: Array<Record<string, unknown>> = [
            { nodeId: "1", role: { value: "RootWebArea" }, childIds: darkMode ? [] : ["2"] },
          ];
          if (!darkMode) {
            nodes.push({ nodeId: "2", parentId: "1", role: { value: "button" }, name: { value: "Checkout" }, backendDOMNodeId: 23, childIds: [] });
          }
          return { nodes };
        }
        return {};
      },
      call: async (expr: string) => {
        if (expr.includes("__ardiaDomEpoch")) {
          const fn = new Function("document", "window", "location", "MutationObserver", `return (${expr})();`) as (
            d: unknown,
            w: unknown,
            l: unknown,
            mo: unknown,
          ) => Record<string, unknown> | null;
          return fn(fakeDoc, fakeWin, { href: "https://example.test/" }, FakeMO);
        }
        if (expr.includes("ardiaBrowse.clickables")) return { known: [], hints: [], fresh: 0, title: "Theme" };
        return [];
      },
      elementsFrom: async () => [],
    } as unknown as Page;

    const prevKey = (globalThis as Record<string, unknown>)["__ardiaDomEpoch"];
    try {
      delete (globalThis as Record<string, unknown>)["__ardiaDomEpoch"];
      const light = await collect(state, page, null, true, { cached: true });
      expect(axReads).toBe(1);
      expect(light.map((n) => n.name)).toEqual(["Checkout"]);

      const hit = await collect(state, page, null, true, { cached: true });
      expect(axReads).toBe(1);
      expect(hit.map((n) => n.name)).toEqual(["Checkout"]);

      darkMode = true;
      const dark = await collect(state, page, null, true, { cached: true });
      expect(axReads).toBe(2);
      expect(dark.map((n) => n.name)).toEqual([]);

      darkMode = false;
      const staticRules = Array.from({ length: 513 }, (_, i) => ({ cssText: `.s-${i} { margin: ${i % 4}px; }`, type: 1 }));
      fakeDoc.styleSheets = [
        { disabled: false, href: null, media: { mediaText: "all" }, cssRules: staticRules },
        {
          disabled: false,
          href: "https://cdn.example.net/theme.css",
          media: { mediaText: "all" },
          get cssRules() {
            throw new Error("SecurityError");
          },
        } as unknown as { disabled: boolean; href: null; media: { mediaText: string }; cssRules: typeof staticRules },
      ];
      const withCdnLight = await collect(state, page, null, true, { cached: true });
      expect(axReads).toBe(3);
      expect(withCdnLight.map((n) => n.name)).toEqual(["Checkout"]);

      darkMode = true;
      const withCdnDark = await collect(state, page, null, true, { cached: true });
      expect(axReads).toBe(4);
      expect(withCdnDark.map((n) => n.name)).toEqual([]);
    } finally {
      const active = (globalThis as Record<string, unknown>)["__ardiaDomEpoch"] as { stop?: () => void } | undefined;
      active?.stop?.();
      if (prevKey !== undefined) (globalThis as Record<string, unknown>)["__ardiaDomEpoch"] = prevKey;
    }
  });
});

describe("ScriptRun.reply BigInt serialization", () => {
  test("serializes bigint fields directly without intermediate jsonCopy round-trip", () => {
    const sent: unknown[] = [];
    const runner = { send: (msg: unknown) => sent.push(msg) } as unknown as Runner;
    const run = new ScriptRun({} as Ctx, runner);
    run.reply(7, { ok: true, text: "ok", data: { count: 42n, nested: { id: 9007199254740993n } } });
    expect(sent.length).toBe(1);
    const payload = sent[0] as { type: string; id: number; answer: string };
    expect(payload.type).toBe("reply");
    expect(JSON.parse(payload.answer)).toEqual({ ok: true, text: "ok", data: { count: "42", nested: { id: "9007199254740993" } } });
  });
});
