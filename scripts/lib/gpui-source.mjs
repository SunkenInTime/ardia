import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

export const root = fileURLToPath(new URL("../../", import.meta.url));
export const readCache = new Map();
export const read = (path) => {
  let text = readCache.get(path);
  if (text === undefined) {
    text = readFileSync(join(root, path), "utf8");
    readCache.set(path, text);
  }
  return text;
};
export const matches = (text, pattern) => [...text.matchAll(pattern)].map((match) => match[1]);
export const quoted = (text) => matches(text, /"([^"\n]+)"/g);
const withoutCommentsCache = new Map();
export const withoutComments = (text) => {
  let clean = withoutCommentsCache.get(text);
  if (clean === undefined) {
    clean = text.replace(/\bb?r(#*)"[\s\S]*?"\1|"(?:\\[\s\S]|[^"\\])*"|'(?:\\.|[^'\\\n])*'|`(?:\\[\s\S]|[^`\\])*`|\/\/[^\n]*|\/\*[\s\S]*?\*\//g,
      (token) => token.startsWith("/") ? token.replace(/[^\n]/g, " ") : token);
    withoutCommentsCache.set(text, clean);
  }
  return clean;
};
export function files(dir, filter) {
  return readdirSync(join(root, dir), { withFileTypes: true }).flatMap((entry) => {
    const path = `${dir}/${entry.name}`;
    if (entry.isDirectory() && !["node_modules", "tests", "race_lab", "fixtures"].includes(entry.name)) return files(path, filter);
    return entry.isFile() && filter(path) ? [path] : [];
  }).sort();
}
export function block(text, pattern, name) {
  const match = pattern.exec(text);
  assert.ok(match?.[1]?.trim(), `cannot read ${name}`);
  return match[1];
}
const rustCache = new Map();
export const rust = (dir) => {
  let list = rustCache.get(dir);
  if (list === undefined) {
    list = files(dir, (path) => /\.rs$/.test(path) && !/(?:^|\/)[^/]*tests?\.rs$/.test(path));
    rustCache.set(dir, list);
  }
  return list;
};
export const sync = "crates/ardia-sync/src";
export const app = "crates/ardia-app/src";
export const webkit = "crates/ardia-webkit/src";
export const counted = "crates/ardia-telemetry/src/counted.rs";
export const ui = "crates/ardia-ui/src";
export const state = "crates/ardia-state/src";
export const testModule = /^[ \t]*#\[cfg\((?:test|all\([^)]*\btest\b[^)]*\))\)\]\s*\n[ \t]*(?:pub(?:\([^)]*\))?\s+)?mod \w+\s*\{/gm;
const productionCache = new Map();
export const production = (text) => {
  const cached = productionCache.get(text);
  if (cached !== undefined) return cached;
  const code = withoutComments(text);
  const literal = /\bb?r(#*)"[\s\S]*?"\1|"(?:\\[\s\S]|[^"\\])*"|'(?:\\.|[^'\\\n])'/g;
  const blank = code.replace(literal, (token) => token.replace(/[^\n]/g, " "));
  let kept = "";
  let from = 0;
  for (const match of blank.matchAll(testModule)) {
    if (match.index < from) continue;
    let at = match.index + match[0].length - 1;
    for (let depth = 0; at < blank.length; at++) {
      if (blank[at] === "{") depth++;
      else if (blank[at] === "}" && --depth === 0) break;
    }
    kept += code.slice(from, match.index) + code.slice(match.index, at + 1).replace(/[^\n]/g, "");
    from = at + 1;
  }
  const result = kept + code.slice(from);
  productionCache.set(text, result);
  return result;
};
export const wallClock = /\bInstant\s*::\s*now\b|\.elapsed\s*\(\s*\)|\bSystemTime\s*::\s*now\b|\bthread\s*::\s*sleep\s*\(/;
export const engine = "crates/ardia-engine/src";
export const telemetry = "crates/ardia-telemetry/src";
export function attributesBefore(text) {
  const attributes = [];
  let rest = text.trimEnd();
  while (rest.endsWith("]")) {
    let depth = 0;
    let at = rest.length - 1;
    for (; at >= 0; at -= 1) {
      if (rest[at] === "]") depth += 1;
      if (rest[at] === "[" && (depth -= 1) === 0) break;
    }
    if (at < 1 || rest[at - 1] !== "#") break;
    attributes.push(rest.slice(at - 1).replace(/\s+/g, " "));
    rest = rest.slice(0, at - 1).trimEnd();
  }
  return attributes;
}
export const rustFnQualifiers = String.raw`(?:pub(?:\([^)]*\))?\s+)?(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?(?:extern\s+(?:"[^"]*"\s+)?)?`;
const rustFnDeclaration = new RegExp(String.raw`^\s*${rustFnQualifiers}fn\s+(\w+)`);
export function rustFns(code) {
  const lines = code.split("\n");
  const starts = lines.flatMap((line, at) => {
    const named = rustFnDeclaration.exec(line);
    return named ? [{ name: named[1], at }] : [];
  });
  return starts.map(({ name, at }, index) => {
    const attributes = attributesBefore(lines.slice(index ? starts[index - 1].at + 1 : 0, at).join("\n"));
    const body = lines.slice(at, index + 1 < starts.length ? starts[index + 1].at : lines.length).join("\n");
    return { name, body, test: attributes.some((attribute) => /^#\[(?:gpui::)?test\b/.test(attribute)) };
  });
}
const rustLiterals = /\bb?r(#*)"[\s\S]*?"\1|b?"(?:\\[\s\S]|[^"\\])*"|b?'(?:\\.|[^'\\\n])'/g;
const maskLiteralsCache = new Map();
export const maskLiterals = (code) => {
  let masked = maskLiteralsCache.get(code);
  if (masked === undefined) {
    masked = code.replace(rustLiterals, (token) => token.replace(/[^\n]/g, " "));
    maskLiteralsCache.set(code, masked);
  }
  return masked;
};
export function functionBody(code, name) {
  const start = new RegExp(`\\bfn ${name}\\b`).exec(code);
  if (!start) return null;
  const open = code.indexOf("{", start.index);
  for (let at = open, depth = 0; at < code.length; at++) {
    if (code[at] === "{") depth++;
    else if (code[at] === "}" && --depth === 0) return code.slice(open, at + 1);
  }
  return null;
}
