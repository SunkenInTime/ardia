import type { Tier, TierCounts } from "./budget.ts";
import { attrs, quoted, shownName } from "./render.ts";
import type { Line } from "./take.ts";
import type { Node } from "./tree.ts";
import { joinedWords } from "../../util/space.ts";
import { codePointCount } from "../../util/codepoints.ts";

export const MIN_FOLD_RUN = 4;
export const MAX_FOLD_SUBTREE = 16;
const MAX_ANCESTOR_HOPS = 6;
const FOLD_CONTAINERS = new Set([
  "row",
  "listitem",
  "article",
  "treeitem",
  "gridcell",
  "cell",
  "option",
  "menuitem",
  "tab",
  "group",
  "generic",
  "figure",
]);

type Block = readonly Line[];

type TreeInfo = {
  roots: readonly Node[];
  parents: Map<Node, Node | null>;
  tin: Map<Node, number>;
  tout: Map<Node, number>;
};

function buildTreeInfo(roots: readonly Node[] | null): TreeInfo | null {
  if (roots === null) return null;
  const parents = new Map<Node, Node | null>();
  const tin = new Map<Node, number>();
  const tout = new Map<Node, number>();
  let timer = 0;
  const stack: { node: Node; parent: Node | null; entered: boolean }[] = [];
  for (let i = roots.length - 1; i >= 0; i -= 1) {
    stack.push({ node: roots[i] as Node, parent: null, entered: false });
  }
  while (stack.length > 0) {
    const frame = stack.pop() as { node: Node; parent: Node | null; entered: boolean };
    if (frame.entered) {
      tout.set(frame.node, timer);
      continue;
    }
    timer += 1;
    parents.set(frame.node, frame.parent);
    tin.set(frame.node, timer);
    stack.push({ node: frame.node, parent: frame.parent, entered: true });
    const children = frame.node.children;
    for (let i = children.length - 1; i >= 0; i -= 1) {
      stack.push({ node: children[i] as Node, parent: frame.node, entered: false });
    }
  }
  return { roots, parents, tin, tout };
}

type Span = { start: number; end: number };

function subtreeEnds(lines: readonly Line[]): number[] {
  const ends = new Array<number>(lines.length).fill(lines.length);
  const levels = lines.map((entry) => entry.level);
  const open: number[] = [];
  for (let index = 0; index < levels.length; index += 1) {
    const level = levels[index] as number;
    while (open.length > 0 && (levels[open.at(-1) as number] as number) >= level) ends[open.pop() as number] = index;
    open.push(index);
  }
  return ends;
}

function splitSpans(ends: readonly number[], start: number, end: number): Span[] {
  const spans: Span[] = [];
  let index = start;
  while (index < end) {
    const stop = Math.min(ends[index] as number, end);
    spans.push({ start: index, end: stop });
    index = stop;
  }
  return spans;
}

function shapeKey(lines: readonly Line[], span: Span): string | null {
  if (span.end <= span.start || span.end - span.start > MAX_FOLD_SUBTREE) return null;
  const root = lines[span.start] as Line;
  if (root.node === null) return null;
  const base = root.level;
  const parts: string[] = [];
  for (let index = span.start; index < span.end; index += 1) {
    const entry = lines[index] as Line;
    if (entry.node === null) return null;
    const rel = entry.level - base;
    if (index > span.start && rel <= 0) return null;
    parts.push(`${rel}:${entry.node.role}`);
  }
  return parts.join("|");
}

function groupShapeKey(group: readonly Line[], baseLevel: number): string | null {
  if (group.length === 0 || group.length > MAX_FOLD_SUBTREE) return null;
  const parts: string[] = [];
  for (const entry of group) {
    if (entry.node === null) return null;
    const rel = entry.level - baseLevel;
    if (rel < 0) return null;
    parts.push(`${rel}:${entry.node.role}`);
  }
  return parts.join("|");
}

function noteNearTarget(note: string | null | undefined): string | null {
  if (!note || !note.startsWith('near "') || !note.endsWith('"')) return null;
  const inner = note.slice(6, -1);
  if (inner.includes('"') || inner.includes("\\")) return null;
  return joinedWords(inner);
}

function safeToken(text: string): string {
  return text.includes("|") || text.includes('"') || text.includes("]") ? quoted(text) : text;
}

function formatCell(
  entry: Line,
  urls: boolean,
  rowNames: ReadonlySet<string> | null,
  isLeaf: boolean,
  seenNears?: Set<string> | null,
): string {
  const node = entry.node as Node;
  const parts: string[] = [];
  if (node.name) parts.push(quoted(node.role === "StaticText" ? node.name : shownName(node.name)));
  const shown = attrs(node, urls, true).map((item) => {
    if (node.ref && item === `ref=${node.ref}`) return `@${node.ref}`;
    if (urls && node.url && item === `url=${node.url}` && (node.url.includes("|") || node.url.includes(",") || node.url.includes("]"))) {
      return `url=${quoted(node.url)}`;
    }
    return item.includes("|") ? safeToken(item) : item;
  });
  if (shown.length > 0) parts.push(`[${shown.join(", ")}]`);
  let out = parts.join(" ");
  if (node.value && node.value !== node.name && node.role !== "StaticText" && node.role !== "link" && node.role !== "heading") {
    const flat = node.value.replaceAll("\n", " ");
    const safe = flat.includes("|") || flat.includes('"') || flat.trim() !== flat ? quoted(flat) : flat;
    out = out ? `${out}: ${safe}` : safe;
  }
  if (node.hints && node.hints.length > 0) {
    const hint = `clickable [${node.hints.map(safeToken).join(", ")}]`;
    out = out ? `${out} ${hint}` : hint;
  }
  if (entry.near) {
    const nearKey = joinedWords(entry.near);
    const redundant = (rowNames !== null && rowNames.has(nearKey)) || (seenNears != null && seenNears.has(nearKey));
    if (!redundant) {
      seenNears?.add(nearKey);
      const nearText = `(near ${quoted(entry.near)})`;
      out = out ? `${out} ${nearText}` : nearText;
    }
  }
  if (entry.note) {
    const nearTarget = rowNames !== null ? noteNearTarget(entry.note) : null;
    const redundant = nearTarget !== null && ((rowNames !== null && rowNames.has(nearTarget)) || (seenNears != null && seenNears.has(nearTarget)));
    if (!redundant) {
      if (nearTarget !== null) seenNears?.add(nearTarget);
      const safeNote = entry.note.includes("|") ? entry.note.replaceAll("|", "\\|") : entry.note;
      const noteText = `(${safeNote})`;
      out = out ? `${out} ${noteText}` : noteText;
    }
  }
  if (!out && isLeaf && node.role !== "generic" && node.role !== "none") return node.role;
  return out;
}

function singleNearRow(block: Block): boolean {
  let only: string | null = null;
  for (const entry of block) {
    if (entry.near) {
      const target = joinedWords(entry.near);
      if (target) {
        if (only === null) only = target;
        else if (only !== target) return false;
      }
    }
    const noteTarget = noteNearTarget(entry.note);
    if (noteTarget !== null && noteTarget) {
      if (only === null) only = noteTarget;
      else if (only !== noteTarget) return false;
    } else if (entry.note?.startsWith('near "')) {
      return false;
    }
  }
  return true;
}

function rowNamesFor(block: Block, excludeCol: number): Set<string> {
  const names = new Set<string>();
  for (let col = 0; col < block.length; col += 1) {
    if (col === excludeCol) continue;
    const name = joinedWords((block[col] as Line).node?.name ?? "");
    if (name) names.add(name);
  }
  return names;
}

function blockParents(block: Block): number[] {
  const parents: number[] = [];
  const stack: number[] = [];
  for (let i = 0; i < block.length; i += 1) {
    const level = (block[i] as Line).level;
    while (stack.length > 0 && (block[stack.at(-1) as number] as Line).level >= level) stack.pop();
    parents.push(stack.length > 0 ? (stack.at(-1) as number) : -1);
    stack.push(i);
  }
  return parents;
}

const BOUNDARY_ROLES = new Set(["cell", "gridcell", "columnheader", "rowheader"]);

function siblingRoleOrdinals(sample: Block, parents: readonly number[]): { ordinal: number[]; totals: Map<string, number> } {
  const counts = new Map<string, number>();
  const ordinal = new Array<number>(sample.length).fill(1);
  for (let i = 0; i < sample.length; i += 1) {
    const role = ((sample[i] as Line).node as Node).role;
    const key = `${parents[i]}:${role}`;
    const next = (counts.get(key) ?? 0) + 1;
    counts.set(key, next);
    ordinal[i] = next;
  }
  return { ordinal, totals: counts };
}

function columnLabel(
  sample: Block,
  col: number,
  parents: readonly number[],
  activeSet: ReadonlySet<number>,
  ordinals: { ordinal: number[]; totals: Map<string, number> },
  includeRootParent = false,
): string {
  const chain: string[] = [((sample[col] as Line).node as Node).role];
  let parent = parents[col] as number;
  while (includeRootParent ? parent >= 0 : parent > 0) {
    const role = ((sample[parent] as Line).node as Node).role;
    const key = `${parents[parent]}:${role}`;
    const multi = (ordinals.totals.get(key) ?? 0) > 1;
    if (activeSet.has(parent) || BOUNDARY_ROLES.has(role)) {
      chain.push(multi ? `${role}[${ordinals.ordinal[parent]}]` : role);
    }
    parent = parents[parent] as number;
  }
  chain.reverse();
  return chain.join(" > ");
}

function foldRun(run: readonly Block[], urls: boolean, containerRole?: string): Line[] | null {
  const sample = run[0] as Block;
  const root = sample[0] as Line;
  const rootNode = root.node as Node;
  const level = root.level;
  const cols = sample.length;
  const hasChild = sample.map((entry, idx) => idx + 1 < cols && (sample[idx + 1] as Line).level > entry.level);
  const rawMatrix = run.map((block) => block.map((entry, col) => formatCell(entry, urls, null, !hasChild[col])));
  const activeCols: number[] = [];
  for (let col = 0; col < cols; col += 1) {
    if (rawMatrix.some((row) => (row[col] as string).length > 0)) activeCols.push(col);
  }
  if (activeCols.length === 0) return null;
  const multiCol = activeCols.length >= 2;
  const matrix = multiCol
    ? run.map((block) => {
        const seenNears = singleNearRow(block) ? new Set<string>() : null;
        return block.map((entry, col) => formatCell(entry, urls, rowNamesFor(block, col), !hasChild[col], seenNears));
      })
    : rawMatrix;
  const indent = "  ".repeat(level);
  const rowIndent = "  ".repeat(level + 1);
  const singleSelf = containerRole === undefined && activeCols.length === 1 && activeCols[0] === 0;
  const parents = blockParents(sample);
  const ordinals = siblingRoleOrdinals(sample, parents);
  const activeSet = new Set(activeCols);
  const roles = activeCols.map((col) => columnLabel(sample, col, parents, activeSet, ordinals, containerRole !== undefined)).join(", ");
  const headerRole = containerRole ?? rootNode.role;
  const headerText = singleSelf
    ? `${indent}- ${run.length}× ${headerRole}:`
    : `${indent}- ${run.length}× ${headerRole} [${roles}]:`;
  const header: Line = { text: headerText, level, ref: null, bare: true, counts: [0, 0, 0], node: null, tier: 2 };
  const foldedRows: Line[] = [];
  for (let idx = 0; idx < run.length; idx += 1) {
    const block = run[idx] as Block;
    const cells = matrix[idx] as string[];
    const rowBody = singleSelf ? (cells[0] || '""') : activeCols.map((col) => cells[col] || '""').join(" | ");
    const refs: string[] = [];
    const counts: TierCounts = [0, 0, 0];
    let tier: Tier = 3;
    for (const entry of block) {
      if (entry.ref) refs.push(entry.ref);
      if (entry.tier < tier) tier = entry.tier;
      counts[entry.tier - 1] = (counts[entry.tier - 1] as number) + 1;
    }
    foldedRows.push({
      text: `${rowIndent}- ${rowBody}`,
      level: level + 1,
      ref: refs[0] ?? null,
      refs: refs.length > 0 ? refs : undefined,
      bare: false,
      counts,
      node: block[0]?.node ?? null,
      tier,
      source: block,
    });
  }
  let unfoldedChars = 0;
  for (const block of run) {
    for (const entry of block) unfoldedChars += codePointCount(entry.text) + 1;
  }
  let foldedChars = codePointCount(header.text) + 1;
  for (const row of foldedRows) foldedChars += codePointCount(row.text) + 1;
  if (foldedChars >= unfoldedChars) return null;
  return [header, ...foldedRows];
}

function sameParent(a: Node | null, b: Node | null, info: TreeInfo | null): boolean {
  if (info === null) return true;
  if (a === null || b === null) return false;
  if (!info.parents.has(a) || !info.parents.has(b)) return false;
  return info.parents.get(a) === info.parents.get(b);
}

function containerAncestors(node: Node | null, info: TreeInfo): Node[] {
  if (node === null || !info.parents.has(node)) return [];
  const out: Node[] = [];
  let cur = info.parents.get(node) ?? null;
  for (let hop = 0; hop < MAX_ANCESTOR_HOPS && cur !== null; hop += 1) {
    if (FOLD_CONTAINERS.has(cur.role)) out.push(cur);
    cur = info.parents.get(cur) ?? null;
  }
  return out;
}

function isSelfOrDescendant(node: Node | null, ancestor: Node, info: TreeInfo): boolean {
  if (node === null) return false;
  const nIn = info.tin.get(node);
  const nOut = info.tout.get(node);
  const aIn = info.tin.get(ancestor);
  const aOut = info.tout.get(ancestor);
  if (nIn === undefined || nOut === undefined || aIn === undefined || aOut === undefined) return false;
  return aIn <= nIn && nOut <= aOut;
}

function spanTouchesOwner(lines: readonly Line[], span: Span, owner: Node, info: TreeInfo): boolean {
  const head = (lines[span.start] as Line).node;
  if (isSelfOrDescendant(head, owner, info)) return true;
  if (span.end - span.start > 1) {
    const tail = (lines[span.end - 1] as Line).node;
    if (isSelfOrDescendant(tail, owner, info)) return true;
  }
  return false;
}

function childAncestorUnder(node: Node, containerParent: Node | null, containerRole: string, info: TreeInfo): Node | null {
  const nIn = info.tin.get(node);
  const nOut = info.tout.get(node);
  if (nIn === undefined || nOut === undefined) return null;
  let siblings: readonly Node[];
  if (containerParent === null) {
    siblings = info.roots;
  } else {
    const pIn = info.tin.get(containerParent);
    const pOut = info.tout.get(containerParent);
    if (pIn === undefined || pOut === undefined || !(pIn < nIn && nOut <= pOut)) return null;
    siblings = containerParent.children;
  }
  let lo = 0;
  let hi = siblings.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >>> 1;
    const child = siblings[mid] as Node;
    const cIn = info.tin.get(child);
    const cOut = info.tout.get(child);
    if (cIn === undefined || cOut === undefined) return null;
    if (nIn < cIn) hi = mid - 1;
    else if (nIn > cOut) lo = mid + 1;
    else {
      if (child === node || child.role !== containerRole) return null;
      return nOut <= cOut ? child : null;
    }
  }
  return null;
}

function tryFoldContainerGroups(
  lines: readonly Line[],
  spans: readonly Span[],
  startIndex: number,
  urls: boolean,
  info: TreeInfo,
  rejectedContainers: Set<Node>,
): { folded: Line[]; nextIndex: number } | null {
  const firstLine = lines[(spans[startIndex] as Span).start] as Line;
  if (firstLine.node === null) return null;
  const baseLevel = firstLine.level;
  let prevSpan: Span | null = null;
  if (startIndex > 0) {
    const immediate = spans[startIndex - 1] as Span;
    const prevHead = (lines[immediate.start] as Line).node;
    const prevTail = (lines[immediate.end - 1] as Line).node;
    if (prevHead === null || prevTail === null) return null;
    prevSpan = immediate;
  }
  const candidates = containerAncestors(firstLine.node, info);
  for (const firstContainer of candidates) {
    if (rejectedContainers.has(firstContainer)) continue;
    if (prevSpan !== null && spanTouchesOwner(lines, prevSpan, firstContainer, info)) continue;
    const containerParent = info.parents.get(firstContainer) ?? null;
    const containerRole = firstContainer.role;
    const groups: Block[] = [];
    const seenContainers = new Set<Node>();
    let cursor = startIndex;
    let firstShape: string | null = null;
    while (cursor < spans.length) {
      const span = spans[cursor] as Span;
      const head = lines[span.start] as Line;
      if (head.level !== baseLevel || head.node === null) break;
      const owner = childAncestorUnder(head.node, containerParent, containerRole, info);
      if (owner === null || seenContainers.has(owner)) break;
      const groupLines: Line[] = [];
      let endCursor = cursor;
      let valid = true;
      while (endCursor < spans.length) {
        const nextSpan = spans[endCursor] as Span;
        const nextHead = lines[nextSpan.start] as Line;
        if (nextHead.node === null) {
          valid = false;
          break;
        }
        if (!isSelfOrDescendant(nextHead.node, owner, info)) break;
        if (nextHead.level !== baseLevel) {
          valid = false;
          break;
        }
        if (groupLines.length + (nextSpan.end - nextSpan.start) > MAX_FOLD_SUBTREE) {
          valid = false;
          break;
        }
        for (let k = nextSpan.start; k < nextSpan.end; k += 1) groupLines.push(lines[k] as Line);
        endCursor += 1;
      }
      if (!valid || groupLines.length === 0) break;
      const shape = groupShapeKey(groupLines, baseLevel);
      if (shape === null) break;
      if (firstShape === null) firstShape = shape;
      else if (shape !== firstShape) break;
      seenContainers.add(owner);
      groups.push(groupLines);
      cursor = endCursor;
    }
    if (groups.length >= MIN_FOLD_RUN) {
      const folded = foldRun(groups, urls, containerRole);
      if (folded !== null) return { folded, nextIndex: cursor };
      for (const owner of seenContainers) rejectedContainers.add(owner);
    }
  }
  return null;
}

type Pending = { line: Line } | { start: number; end: number };

function unfoldedSpans(spans: readonly Span[], lines: readonly Line[]): Pending[] {
  const items: Pending[] = [];
  for (const span of spans) {
    items.push({ line: lines[span.start] as Line });
    if (span.end - span.start > 1) items.push({ start: span.start + 1, end: span.end });
  }
  return items;
}

function foldSequence(lines: readonly Line[], ends: readonly number[], start: number, end: number, urls: boolean, info: TreeInfo | null): Pending[] {
  const spans = splitSpans(ends, start, end);
  const keys = spans.map((span) => shapeKey(lines, span));
  const rejectedContainers = new Set<Node>();
  const items: Pending[] = [];
  let index = 0;
  while (index < spans.length) {
    if (info !== null) {
      const grouped = tryFoldContainerGroups(lines, spans, index, urls, info, rejectedContainers);
      if (grouped !== null) {
        for (const line of grouped.folded) items.push({ line });
        index = grouped.nextIndex;
        continue;
      }
    }
    const rootLine = lines[(spans[index] as Span).start] as Line;
    const key = keys[index] ?? null;
    if (key !== null) {
      let stop = index + 1;
      while (stop < spans.length) {
        const nextRoot = lines[(spans[stop] as Span).start] as Line;
        if (nextRoot.level !== rootLine.level || keys[stop] !== key || !sameParent(rootLine.node, nextRoot.node, info)) break;
        stop += 1;
      }
      if (stop - index >= MIN_FOLD_RUN) {
        const run = spans.slice(index, stop);
        const folded = foldRun(run.map((span) => lines.slice(span.start, span.end)), urls);
        if (folded !== null) for (const line of folded) items.push({ line });
        else items.push(...unfoldedSpans(run, lines));
        index = stop;
        continue;
      }
    }
    items.push(...unfoldedSpans(spans.slice(index, index + 1), lines));
    index += 1;
  }
  return items;
}

export function foldLines(lines: readonly Line[], urls: boolean, roots: readonly Node[] | null = null): Line[] {
  if (lines.length < MIN_FOLD_RUN) return [...lines];
  const info = buildTreeInfo(roots);
  const ends = subtreeEnds(lines);
  const out: Line[] = [];
  const pending: Pending[] = [{ start: 0, end: lines.length }];
  while (pending.length > 0) {
    const item = pending.pop() as Pending;
    if ("line" in item) {
      out.push(item.line);
      continue;
    }
    const items = foldSequence(lines, ends, item.start, item.end, urls, info);
    for (let index = items.length - 1; index >= 0; index -= 1) pending.push(items[index] as Pending);
  }
  return out;
}
