import assert from "node:assert/strict";
import { posix } from "node:path";
import splitBaselines from "../../tools/lint-rules/split-baselines.cjs";
import { changeBase, gitIn } from "./change-base.mjs";
import { attributesBefore, maskLiterals, production, read, root, withoutComments } from "./gpui-source.mjs";

const LINE_LIMIT = 600;
const BOOL_LIMIT = 3;

const productionLineCount = (text) => production(text).split("\n").filter((line) => line.trim()).length;

export function topLevelArgs(call, raw = call) {
  const args = [];
  let depth = 0;
  let from = 1;
  for (let at = 1; at < call.length - 1; at++) {
    if ("([{".includes(call[at])) depth++;
    else if (")]}".includes(call[at])) depth--;
    else if (call[at] === "," && depth === 0) {
      args.push(raw.slice(from, at).trim());
      from = at + 1;
    }
  }
  args.push(raw.slice(from, call.length - 1).trim());
  return args;
}

export function closingBrace(text, open) {
  for (let depth = 0, at = open; at < text.length; at++) {
    if (text[at] === "{") depth++;
    else if (text[at] === "}" && --depth === 0) return at;
  }
  return text.length;
}

function requiresTest(predicate, negated = false) {
  if (predicate === "test") return !negated;
  const call = /^(all|any|not)\s*(\(.*\))$/.exec(predicate);
  if (!call) return false;
  const args = topLevelArgs(call[2]).filter(Boolean);
  if (call[1] === "not") return requiresTest(args[0], !negated);
  const required = (arg) => requiresTest(arg, negated);
  return (call[1] === "all") !== negated ? args.some(required) : args.length > 0 && args.every(required);
}

export function outOfLineTestRoots(path, text, code) {
  const dir = /\/(?:lib|main|mod)\.rs$/.test(path) ? posix.dirname(path) : path.slice(0, -3);
  const roots = [];
  const parents = [];
  for (const match of code.matchAll(/\b(?:pub(?:\([^)]*\))?\s+)?mod\s+(?:r#)?(\w+)\s*([;{])/g)) {
    while (parents.at(-1)?.end < match.index) parents.pop();
    const parent = parents.at(-1);
    const attributes = attributesBefore(text.slice(0, match.index));
    const gated = parent?.gated || attributes.some((attribute) => {
      const cfg = /^#\[\s*cfg\s*\((.*)\)\s*\]$/.exec(attribute);
      return cfg && requiresTest(maskLiterals(cfg[1]).replace(/,\s*$/, "").trim());
    });
    const file = attributes.join(" ").match(/#\[\s*path\s*=\s*"([^"]+)"\s*\]/)?.[1];
    const base = parent?.dir ?? (file ? posix.dirname(path) : dir);
    const target = posix.join(base, file ?? match[1]);
    if (match[2] === "{") {
      parents.push({ dir: target, gated, end: closingBrace(code, match.index + match[0].length - 1) });
    } else if (gated) {
      roots.push(target.replace(/(?:\/mod)?\.rs$/, ""));
    }
  }
  return roots;
}

export function structBodyStart(code, from) {
  let angle = 0;
  for (let at = from; at < code.length; at++) {
    const ch = code[at];
    if (ch === "<") angle++;
    else if (ch === ">") angle = Math.max(0, angle - 1);
    else if (angle === 0 && ch === "{") return at;
    else if (angle === 0 && ch === ";") return -1;
  }
  return -1;
}

function structBoolCounts(path, code) {
  return [...code.matchAll(/\bstruct\s+((?:r#)?\w+)/g)].map((match) => {
    const open = structBodyStart(code, match.index + match[0].length);
    const fields = open < 0 ? [] : topLevelArgs(code.slice(open, closingBrace(code, open) + 1));
    return [`${path}::${match[1]}`, fields.filter((field) => /\b\w+\s*:\s*bool$/.test(field)).length];
  });
}

function structureCounts(paths, source) {
  const testRoots = [];
  const oversized = [];
  const structs = [];
  for (const path of paths) {
    const text = source(path);
    const uncommented = withoutComments(text);
    const code = maskLiterals(uncommented);
    if (!/\/(?:tests|race_lab|fixtures)\/|[/_]tests?\.rs$/.test(path) && !/^\s*#!\[cfg\(test\)\]/.test(text)) {
      const lines = productionLineCount(text);
      if (lines > LINE_LIMIT) oversized.push([path, lines]);
      testRoots.push(...outOfLineTestRoots(path, uncommented, code));
    }
    structs.push(...structBoolCounts(path, code));
  }
  const inTests = (path) => testRoots.some((root) => path === `${root}.rs` || path.startsWith(`${root}/`));
  return { structs, files: oversized.filter(([path]) => !inTests(path)) };
}

export function overOnMain({ cwd = root, event, source = read } = {}) {
  const git = gitIn(cwd);
  const { base } = changeBase({ cwd, event });
  if (!base || base === git("rev-parse", "HEAD")?.trim()) return () => false;
  const list = (...args) => git(...args, "--", "crates")?.split("\0").filter((path) => path.endsWith(".rs"));
  const show = (path) => git("show", `${base}:${path}`);
  let counts, baselines;
  const countsOnMain = () => {
    const changed = new Set(list("diff", "--name-only", "--no-renames", "-z", base) ?? []);
    const { structs, files } = structureCounts(list("ls-tree", "-r", "--name-only", "-z", base) ?? [], (path) => changed.has(path) ? show(path) ?? "" : source(path));
    return [...structs, ...files];
  };
  return (key, count, allowed) => {
    counts ??= countsOnMain();
    const [path, struct] = key.split("::");
    baselines ??= JSON.parse(show(splitBaselines.STRUCTURE) ?? "{}");
    const limits = baselines[path] ?? {};
    const limit = struct ? limits.structBools?.[struct] ?? BOOL_LIMIT : limits.productionLines ?? LINE_LIMIT;
    if (allowed < limit) return false;
    const enough = counts.filter(([name, before]) => name === key && before >= count).sort(([, a], [, b]) => a - b)[0];
    if (enough) counts.splice(counts.indexOf(enough), 1);
    return enough !== undefined;
  };
}

export function checkRustStructure(paths, ceilings, source = read, wasOver = () => false) {
  const changes = [];
  const already = [];
  const { structs, files } = structureCounts(paths, source);
  function check(remaining, [key, count], limit) {
    if (count <= limit) return;
    const allowed = remaining[key] ?? limit;
    if (count > allowed) (wasOver(key, count, allowed) ? already : changes).push(`${key} ${count} exceeds ${allowed}`);
  }
  const { productionLines = {}, structBools = {} } = ceilings;
  for (const struct of structs) check(structBools, struct, BOOL_LIMIT);
  for (const file of files) check(productionLines, file, LINE_LIMIT);
  assert.deepEqual(changes, [], `split growing files or structs so they stay within their limits in ${splitBaselines.STRUCTURE}`);
  const names = new Set(structs.map(([name]) => name));
  const gone = [...Object.keys(productionLines).filter((path) => !paths.includes(path)), ...Object.keys(structBools).filter((name) => !names.has(name))];
  assert.deepEqual(gone, [], `delete the ${splitBaselines.STRUCTURE} entries of files and structs that no longer exist`);
  return already;
}
