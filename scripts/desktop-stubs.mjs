import { existsSync, readdirSync, readFileSync } from "node:fs";
import { basename, dirname, join, relative, resolve } from "node:path";

export const STUBS_DIR = "spec/desktop-stubs";
export const UMBRELLA_FILE = "scripts/umbrella-issues.json";
const MODULES_PER_ISSUE = 6;
const DESKTOP = ["macos", "linux", "windows"];
const FALLBACK = ["linux", "windows"];
const MOD_RS_FILES = new Set(["mod.rs", "lib.rs", "main.rs"]);
const TRACKED = /^tracked:#([1-9][0-9]*)$/;
const DESKTOP_ONLY = /^desktop-only:[a-z0-9][a-z0-9-]*$/;
const NOOP_EXPRESSION = new RegExp(
  "^(?:" +
    [
      "",
      "\\(\\)",
      "false",
      "None",
      "0(?:\\.0)?(?:[iu](?:8|16|32|64|128|size)|f32|f64)?",
      '""',
      "(?:Vec|String|[A-Z][A-Za-z]*(?:Map|Set))::new\\(\\)",
      "vec!\\[\\]",
      "(?:[A-Za-z_][A-Za-z0-9_]*::)*default\\(\\)",
      "(?:std::)?iter::empty\\(\\)",
      "Ok\\((?:\\(\\)|None|false|0|Vec::new\\(\\)|Default::default\\(\\))\\)",
      "Some\\(\\(\\)\\)",
      "(?:unimplemented|todo)!\\(\\)",
    ].join("|") +
    ")$",
);

function cfgParts(text) {
  const parts = [];
  let depth = 0;
  let from = 0;
  for (let at = 0; at <= text.length; at += 1) {
    if (text[at] === "(") depth += 1;
    else if (text[at] === ")") depth -= 1;
    else if (at === text.length || (text[at] === "," && depth === 0)) {
      if (text.slice(from, at).trim()) parts.push(text.slice(from, at).trim());
      from = at + 1;
    }
  }
  return parts;
}

export function cfgHolds(condition, os) {
  const call = condition.match(/^(all|any|not)\s*\(([^]*)\)$/);
  if (call) {
    const values = cfgParts(call[2]).map((part) => cfgHolds(part, os));
    if (call[1] === "not") return values[0] === null ? null : !values[0];
    const settles = call[1] === "any";
    if (values.includes(settles)) return settles;
    return values.includes(null) ? null : !settles;
  }
  if (condition === "test" || condition === "kani") return false;
  if (condition === "unix") return os !== "windows";
  if (condition === "windows") return os === "windows";
  const [, key, value] = condition.match(/^(target_os|target_family|target_vendor)\s*=\s*"([^"]*)"$/) ?? [];
  if (key === "target_os") return value === os;
  if (key === "target_family") return value === (os === "windows" ? "windows" : "unix");
  if (key === "target_vendor") return (value === "apple") === (os === "macos");
  return null;
}

function builtOn(attrs, os) {
  return attrs.every((attr) => {
    const condition = attr.match(/^cfg\s*\(([^]*)\)$/);
    return !condition || cfgHolds(condition[1].trim(), os) !== false;
  });
}

function withoutTurbofish(expression) {
  let out = "";
  let at = 0;
  while (at < expression.length) {
    if (!expression.startsWith("::<", at)) {
      out += expression[at];
      at += 1;
      continue;
    }
    let depth = 0;
    let end = at + 2;
    for (; end < expression.length; end += 1) {
      if (expression[end] === "<") depth += 1;
      else if (expression[end] === ">" && expression[end - 1] !== "-") {
        depth -= 1;
        if (depth === 0) break;
      }
    }
    if (depth !== 0) return expression;
    at = end + 1;
  }
  return out;
}

export function noopExpression(body) {
  const expression = body.replace(/;$/, "").trim().replace(/^return\b\s*/, "").replace(/\s+/g, "");
  return NOOP_EXPRESSION.test(withoutTurbofish(expression));
}

const DISCARDED_INPUTS = /^let\s+_[A-Za-z0-9_]*\s*=\s*(?:&?[A-Za-z_][A-Za-z0-9_]*|\(\s*(?:&?[A-Za-z_][A-Za-z0-9_]*\s*,\s*)*(?:&?[A-Za-z_][A-Za-z0-9_]*\s*,?\s*)?\))\s*;\s*/;

const LITERALS = /\bb?r(#*)"[\s\S]*?"\1|b?"(?:\\[\s\S]|[^"\\])*"|b?'(?:\\.|[^'\\\n])'|\/\/[^\n]*|\/\*[\s\S]*?\*\//g;

export function maskRust(source) {
  return source.replace(LITERALS, (token) => {
    if (token.startsWith("/")) return token.replace(/[^\n]/g, " ");
    const quote = token.indexOf(token.includes('"') ? '"' : "'");
    const head = token.slice(0, quote + 1);
    const tail = token.slice(token.lastIndexOf(token[quote]));
    const body = token.slice(head.length, token.length - tail.length);
    return head + body.replace(/[^\n]/g, "x") + tail;
  });
}

function matching(text, open) {
  const pairs = { "{": "}", "(": ")", "[": "]" };
  const stack = [];
  for (let at = open; at < text.length; at += 1) {
    const ch = text[at];
    if (pairs[ch]) stack.push(pairs[ch]);
    else if (ch === "}" || ch === ")" || ch === "]") {
      if (stack.pop() !== ch) return -1;
      if (stack.length === 0) return at;
    }
  }
  return -1;
}

function headerEnd(text, from) {
  let depth = 0;
  for (let at = from; at < text.length; at += 1) {
    const ch = text[at];
    if (ch === "(" || ch === "[") depth += 1;
    else if (ch === ")" || ch === "]") depth -= 1;
    else if (depth === 0 && (ch === "{" || ch === ";")) return at;
  }
  return -1;
}

function lineOf(text, at) {
  let line = 1;
  for (let i = 0; i < at; i += 1) if (text.charCodeAt(i) === 10) line += 1;
  return line;
}

function implName(header) {
  const target = header.replace(/^\s*(?:unsafe\s+)?impl\s*(?:<[^{]*?>\s*)?/, "").replace(/\bwhere\b[^]*$/, "");
  const forSplit = target.split(/\s+for\s+/);
  const type = (forSplit[1] ?? forSplit[0]).trim();
  return type.replace(/<[^]*$/, "").replace(/^&(?:'\w+\s+)?(?:mut\s+)?/, "").split("::").pop().trim();
}

export function parseItems(masked, original = masked, start = 0, end = masked.length, scope = [], out = { stubs: [], mods: [], includes: [] }, within = DESKTOP) {
  let at = start;
  let attrs = [];
  while (at < end) {
    const rest = masked.slice(at, end);
    const space = rest.match(/^\s+/);
    if (space) {
      at += space[0].length;
      continue;
    }
    if (masked.startsWith("#!", at) || masked.startsWith("#[", at)) {
      const open = masked.indexOf("[", at);
      const close = matching(masked, open);
      if (close < 0) break;
      const attr = original.slice(open + 1, close).replace(/\s+/g, " ").trim();
      if (masked[at + 1] === "!") within = within.filter((os) => builtOn([attr], os));
      else attrs.push(attr);
      at = close + 1;
      continue;
    }
    const stop = headerEnd(masked, at);
    if (stop < 0 || stop >= end) break;
    const header = masked.slice(at, stop).replace(/\s+/g, " ").trim();
    const builds = within.filter((os) => builtOn(attrs, os));
    const skipped = !FALLBACK.some((os) => builds.includes(os));
    const stub = (name) => out.stubs.push({ symbol: [...scope, name].join("::"), line: lineOf(masked, at), builds });
    const itemAttrs = attrs;
    attrs = [];
    if (/^(?:pub(?:\([^)]*\))?\s+)?(?:const|static)\s+(?!fn\b|unsafe\b|async\b|extern\b)/.test(header)) {
      let semi = stop;
      while (semi >= 0 && masked[semi] === "{") {
        const close = matching(masked, semi);
        semi = close < 0 ? -1 : headerEnd(masked, close + 1);
      }
      if (semi < 0) break;
      const full = masked.slice(at, semi).replace(/\s+/g, " ").trim();
      const constant = full.match(/^(?:pub(?:\([^)]*\))?\s+)?(?:const|static)\s+(?:mut\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*:\s*([^=]+?)\s*=\s*(.*)$/);
      if (!skipped && constant && ((constant[2] === "bool" && constant[3] === "false") || (/^Option\b/.test(constant[2]) && constant[3] === "None"))) {
        stub(constant[1]);
      }
      at = semi + 1;
      continue;
    }
    const isBlock = masked[stop] === "{";
    const close = isBlock ? matching(masked, stop) : stop;
    if (close < 0) break;
    const include = original.slice(at, stop).match(/^include!\s*\(\s*"([^"]+)"\s*\)$/);
    if (include && builds.length) out.includes.push({ path: include[1], builds });
    const mod = header.match(/^(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)$/);
    const fn = header.match(/^(?:pub(?:\([^)]*\))?\s+)?(?:(?:const|async|unsafe|default|extern(?:\s+"x*")?)\s+)*fn\s+([A-Za-z_][A-Za-z0-9_]*)\b/);
    if (mod) {
      const inside = { stubs: out.stubs, mods: [], includes: [] };
      if (isBlock && builds.length) parseItems(masked, original, stop + 1, close, [...scope, mod[1]], inside, builds);
      if (builds.length) out.mods.push({ name: mod[1], attrs: itemAttrs, builds, inline: isBlock ? inside : null });
    } else if (fn && isBlock) {
      if (!skipped) {
        let body = masked.slice(stop + 1, close).replace(/\s+/g, " ").trim();
        while (DISCARDED_INPUTS.test(body)) body = body.replace(DISCARDED_INPUTS, "");
        if (noopExpression(body)) {
          stub(fn[1]);
        }
      }
    } else if (isBlock && !skipped && /^(?:unsafe\s+)?impl\b/.test(header)) {
      parseItems(masked, original, stop + 1, close, [...scope, implName(header)], { stubs: out.stubs, mods: [], includes: [] }, builds);
    } else if (isBlock && !skipped && /^(?:pub(?:\([^)]*\))?\s+)?(?:unsafe\s+)?trait\s+([A-Za-z_][A-Za-z0-9_]*)/.test(header)) {
      const name = header.match(/trait\s+([A-Za-z_][A-Za-z0-9_]*)/)[1];
      parseItems(masked, original, stop + 1, close, [...scope, name], { stubs: out.stubs, mods: [], includes: [] }, builds);
    }
    at = close + 1;
  }
  return out;
}

function pathsOn(attrs, os) {
  const paths = [];
  for (const attr of attrs) {
    const plain = attr.match(/^path\s*=\s*"([^"]+)"$/);
    if (plain) return { paths: [...paths, plain[1]], settled: true };
    const chosen = attr.match(/^cfg_attr\s*\(([^]*),\s*path\s*=\s*"([^"]+)"\s*,?\s*\)$/);
    const holds = chosen ? cfgHolds(chosen[1].trim(), os) : false;
    if (holds !== false) paths.push(chosen[2]);
    if (holds) return { paths, settled: true };
  }
  return { paths, settled: false };
}

function defaultFiles(base, name) {
  const flat = join(base, `${name}.rs`);
  const nested = join(base, name, "mod.rs");
  if (existsSync(flat)) return [flat];
  if (existsSync(nested)) return [nested];
  return [flat];
}

const parsedFiles = new Map();

function parseFile(file) {
  const original = readFileSync(file, "utf8");
  const known = parsedFiles.get(file);
  if (known?.original === original) return known.parsed;
  const parsed = parseItems(maskRust(original), original);
  parsedFiles.set(file, { original, parsed });
  return parsed;
}

function walk(file, modRs, os, built, missing) {
  if (built.has(file)) return;
  if (!existsSync(file)) {
    missing.add(file);
    return;
  }
  const parsed = parseFile(file);
  built.set(file, parsed);
  const follow = ({ mods, includes }, besides, children) => {
    for (const { path, builds } of includes) {
      if (builds.includes(os)) walk(resolve(dirname(file), path), true, os, built, missing);
    }
    for (const mod of mods) {
      if (!mod.builds.includes(os)) continue;
      const { paths, settled } = pathsOn(mod.attrs, os);
      if (mod.inline) {
        const dir = paths.length ? resolve(besides, paths[0]) : join(children, mod.name);
        follow(mod.inline, dir, dir);
        continue;
      }
      for (const path of paths) walk(resolve(besides, path), true, os, built, missing);
      if (settled) continue;
      for (const child of defaultFiles(children, mod.name)) {
        if (paths.length && !existsSync(child)) continue;
        walk(child, MOD_RS_FILES.has(basename(child)), os, built, missing);
      }
    }
  };
  follow(parsed, dirname(file), modRs ? dirname(file) : join(dirname(file), basename(file, ".rs")));
}

function crateRoots(repoRoot) {
  const crates = resolve(repoRoot, "crates");
  return readdirSync(crates).flatMap((crate) =>
    ["lib.rs", "main.rs"].map((root) => join(crates, crate, "src", root)).filter((root) => existsSync(root)));
}

export function moduleKey(repoRoot, file) {
  const path = relative(resolve(repoRoot, "crates"), file).replace(/\\/g, "/");
  const [crate, ...rest] = path.split("/");
  const segments = rest.filter((segment, index) => !(index === 0 && segment === "src"));
  const last = segments.pop().replace(/\.rs$/, "");
  if (last !== "mod" && !(last === "platform" && segments.length)) segments.push(last);
  return [crate, ...segments].join(".");
}

export function scanDesktopStubs(repoRoot) {
  const modules = new Map();
  const missing = new Set();
  const built = Object.fromEntries(DESKTOP.map((os) => [os, new Map()]));
  for (const root of crateRoots(repoRoot)) {
    for (const os of DESKTOP) walk(root, true, os, built[os], missing);
  }
  const unresolved = [...missing].map((file) => relative(repoRoot, file));
  for (const [file, parsed] of [...built.linux, ...[...built.windows].filter(([file]) => !built.linux.has(file))].sort()) {
    const stubs = new Map();
    const stubbedOn = new Map();
    for (const { symbol, line, builds } of parsed.stubs) {
      const onMac = built.macos.has(file) && builds.includes("macos");
      const elsewhere = FALLBACK.filter((os) => built[os].has(file) && builds.includes(os));
      if (onMac || elsewhere.length === 0) continue;
      if (!stubs.has(symbol)) stubs.set(symbol, line);
      stubbedOn.set(symbol, new Set([...(stubbedOn.get(symbol) ?? []), ...elsewhere]));
    }
    if (stubs.size === 0) continue;
    const key = moduleKey(repoRoot, file);
    const source = relative(repoRoot, file).replace(/\\/g, "/");
    if (modules.has(key)) unresolved.push(`${source} and ${modules.get(key).source} share module key ${key}`);
    else modules.set(key, { source, stubs, stubbedOn });
  }
  return { modules, unresolved };
}

export function readBaselines(repoRoot) {
  const dir = resolve(repoRoot, STUBS_DIR);
  const baselines = new Map();
  if (!existsSync(dir)) return baselines;
  for (const entry of readdirSync(dir).sort()) {
    if (!entry.endsWith(".json")) continue;
    baselines.set(entry.slice(0, -5), JSON.parse(readFileSync(join(dir, entry), "utf8")));
  }
  return baselines;
}

export function readUmbrellas(repoRoot) {
  const file = resolve(repoRoot, UMBRELLA_FILE);
  return existsSync(file) ? JSON.parse(readFileSync(file, "utf8")) : {};
}

export function umbrellaErrors(baselines, umbrellas) {
  const errors = [];
  const modulesOf = new Map();
  for (const [key, { stubs }] of baselines) {
    for (const [symbol, status] of Object.entries(stubs ?? {})) {
      const number = typeof status === "string" && status.match(TRACKED)?.[1];
      if (!number) continue;
      if (Object.hasOwn(umbrellas, number)) {
        errors.push(`${STUBS_DIR}/${key}.json ${symbol} points at #${number}, which covers ${umbrellas[number]} and says nothing about this stub; name the issue about what is missing, or desktop-only:<reason>`);
      }
      modulesOf.set(number, (modulesOf.get(number) ?? new Set()).add(key));
    }
  }
  for (const [number, keys] of modulesOf) {
    if (keys.size > MODULES_PER_ISSUE && !Object.hasOwn(umbrellas, number)) {
      errors.push(`#${number} tracks stubs in ${keys.size} modules (${[...keys].join(", ")}), so it no longer says what each one lacks; at most ${MODULES_PER_ISSUE} may share an issue, file one per missing thing`);
    }
  }
  return errors;
}

export function validateDesktopStubs({ modules, baselines, unresolved = [], umbrellas = {} }) {
  const errors = unresolved.map((path) => `desktop-stubs: module file ${path} could not be resolved; teach scripts/desktop-stubs.mjs its layout`);
  errors.push(...umbrellaErrors(baselines, umbrellas));
  for (const [key, found] of modules) {
    const file = `${STUBS_DIR}/${key}.json`;
    const baseline = baselines.get(key);
    if (!baseline) {
      const listed = [...found.stubs].map(([symbol, line]) => `${found.source}:${line} ${symbol}`).join(", ");
      errors.push(`Un-baselined non-macOS stub(s) in ${found.source}: ${listed}. Implement them for Linux and Windows, or add ${file} listing each symbol as tracked:#N or desktop-only:<reason>`);
      continue;
    }
    if (baseline.source !== found.source) {
      errors.push(`${file} source must be "${found.source}", got ${JSON.stringify(baseline.source)}`);
    }
    const listed = baseline.stubs && typeof baseline.stubs === "object" ? baseline.stubs : {};
    const names = Object.keys(listed);
    const sorted = [...names].sort();
    if (names.some((name, index) => name !== sorted[index])) errors.push(`${file} stubs must be sorted lexicographically`);
    for (const extra of Object.keys(baseline)) {
      if (extra !== "source" && extra !== "stubs") errors.push(`${file} has unknown key "${extra}"`);
    }
    for (const [symbol, line] of found.stubs) {
      if (!Object.hasOwn(listed, symbol)) {
        errors.push(`Un-baselined non-macOS stub ${found.source}:${line} ${symbol}: implement it for Linux and Windows or list it in ${file}`);
      }
    }
    for (const symbol of names) {
      const status = listed[symbol];
      if (typeof status !== "string" || !(TRACKED.test(status) || DESKTOP_ONLY.test(status))) {
        errors.push(`${file} ${symbol} must be tracked:#N or desktop-only:<reason>, got ${JSON.stringify(status)}`);
      }
      if (!found.stubs.has(symbol)) {
        errors.push(`Stale entry ${symbol} in ${file}: ${found.source} no longer stubs it, delete the entry (baselines only shrink)`);
      }
    }
  }
  for (const key of baselines.keys()) {
    if (!modules.has(key)) errors.push(`Stale baseline ${STUBS_DIR}/${key}.json: its module has no non-macOS stubs left, delete the file`);
  }
  return errors;
}

export function checkDesktopStubs(repoRoot) {
  const { modules, unresolved } = scanDesktopStubs(repoRoot);
  const baselines = readBaselines(repoRoot);
  let stubs = 0;
  for (const found of modules.values()) stubs += found.stubs.size;
  return { errors: validateDesktopStubs({ modules, baselines, unresolved, umbrellas: readUmbrellas(repoRoot) }), modules: modules.size, stubs };
}
