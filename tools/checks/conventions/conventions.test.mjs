import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import { appendFileSync, cpSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { posix } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  ACCEPTED_RISK_LISTS,
  annotationSkipMarkers,
  helpExempt,
  jsOutputReadAtExit,
  jsRcShells,
  jsSkipMarkers,
  jsSleeps,
  listMarkers,
  powershellSleeps,
  pythonSkipMarkers,
  pythonSleeps,
  resolveMarker,
  shellInlineScripts,
  shellMkdirLocks,
  shellSleeps,
  shellUncheckedFolders,
  swiftSkipMarkers,
  swiftTimeoutSucceeds,
} from "./houseRules.mjs";
import { embeddedToSource, scanHashSimple, scanMarkup, scanPowerShell, scanPython, scanShell, scanYaml } from "./scanners.mjs";
import { unusedScripts } from "./unusedScripts.mjs";

const RULES = ["native-loops", "size", "env", "naming", "comments", "file-names", "bare-sleep", "bash-rc", "exit-output", "process-exit", "mkdir-lock", "mktemp-cd", "test-folder", "expiring-skip", "docker-digest", "iphone-app-storage"];
const SIZE_CAP = { js: 400, native: 600 };
const GENERATED = new Set([".github/pdd-kit/trust-gate.mjs"]);
const ONE_INJECTED_SCRIPT = new Set(["packages/ardiacore/ios/page_script.js"]);
const LAUNCH_CONFIG = [/^packages\/ardiacore\/ios\/ArdiaLaunchConfig\.\w+$/];
const MIGRATION_FILE = /(?:^|\/)(?:LegacyMigration\.swift|legacy\.ts|\w*[Mm]igrations?\.(?:ts|swift|mm|m))$/;
const ENGINE_ENV_READS = {
  "engine/ardiacore/src/ardia/core/ac_main_delegate.cc": [
    "std::string EnvironmentThatOpensTheProfile(base::Environment& env) {",
    "std::unique_ptr<base::Environment> env = base::Environment::Create();",
  ],
  "engine/chromium/src/chrome/browser/ardia/ac_ipc_host.cc": ["std::unique_ptr<base::Environment> env = base::Environment::Create();"],
  "engine/chromium/src/chrome/browser/ardia/ac_scripts_policy.cc": ['if (const char* home = getenv("HOME")) {'],
};

const APP_SRC = "apps/browser/src/";
const BASELINE_PATH = "tools/checks/conventions/conventions-baseline.json";
const tiedToOneRepository = spawnSync("git", ["rev-parse", "--local-env-vars"], { encoding: "utf8" }).stdout.trim().split("\n");
for (const name of tiedToOneRepository) if (!name.startsWith("GIT_CONFIG_")) delete process.env[name];

const ROOT = fileURLToPath(new URL("../../../", import.meta.url));
const ONLY_AT = process.argv.indexOf("--only");
const ARGS = ONLY_AT >= 0 ? process.argv.slice(0, ONLY_AT) : process.argv;
const ONLY = ONLY_AT >= 0 ? new Set(process.argv.slice(ONLY_AT + 1)) : null;
const flagValue = (flag) => {
  const at = ARGS.indexOf(flag);
  if (at < 0) return null;
  const value = ARGS[at + 1];
  if (value === undefined || value.startsWith("--")) {
    console.error(`${flag} needs a value`);
    process.exit(2);
  }
  return value;
};
const REPO = flagValue("--repo") ? posix.join(flagValue("--repo"), "/") : ROOT;
const FROM_COMMIT = flagValue("--commit");
const METADATA_REV = FROM_COMMIT ?? (ARGS.includes("--from-head") ? "HEAD" : null);
const repoFile = (path) => (METADATA_REV ? git(["show", `${METADATA_REV}:${path}`]).toString() : readFileSync(REPO + path, "utf8"));

const SOURCE_FILE = /\.(?:tsx?|mjs|js|swift|h|m|mm|cc|mojom)$/;
const SCOPE_FILE = /^(?:apps\/browser\/src\/|packages\/[^/]+\/(?:src|ios)\/|engine\/(?:ardiacore|chromium)\/src\/)/;
const ANDROID_SOURCE = /^(?:packages\/[^/]+|mobile\/shared)\/android\/.*\.(?:kt|java)$/;
const TEST_FILE = /\.test\.[cm]?[jt]sx?$|(?:^|\/)(?:test-native|fixtures|tests|Tests)\/|(?:^|\/)test-(?:loader|hooks)\.mjs$/;

const TOOL_DIRECTIVE =
  /^(?:\/\/+|\/\*+)\s*(?:@ts-(?:expect-error|ignore|nocheck|check)|eslint-(?:disable|enable|env)|swiftlint:|swift-format-ignore|swift-tools-version:|prettier-ignore|clang-format (?:on|off)|NOLINT|nogncheck|IWYU pragma|[#@]__PURE__|# sourceURL=|# sourceMappingURL=|<reference\s|@jsxImportSource\s|@vite-ignore|webpack\w+:|stylelint-(?:disable|enable)|ktlint-(?:disable|enable)|@formatter:(?:on|off)|noinspection\s|biome-ignore|TRUSTED(?:\([^)\n]*\))?:\s|pdd_spot:\s|(?:c8|v8|istanbul) ignore\b)|^\/\*\*\s*@(?:type|satisfies)\s*\{.*\}\s*\*\/$|^\/\*\s*globals?\s+[\w$,\s]+\*\/$/;
const HASH_DIRECTIVE =
  /^#\s*(?:shellcheck\s|noqa\b|type:\s|pyright:|mypy:|pylint:|ruff:|fmt:\s*(?:on|off|skip)|isort:|nosec\b|pragma:?\s|yaml-language-server:|zizmor:|actionlint\b|syntax=|escape=|check=|requires\s+-|frozen_string_literal:|-\*-|vim?:|coding[:=]|rubocop:|cspell:|codespell:)/i;
const MARKUP_DIRECTIVE = /^<!--\s*(?:prettier-ignore|htmlhint\s|eslint-|markdownlint-)/;
const LICENSE_HEADER = /copyright|licen[cs]e|spdx|\b(?:MIT|ISC|Apache-2\.0|BSD-[23]-Clause|MPL-2\.0)\b/i;
const NESTED_COMMENTS = new Set(["swift", "kotlin", "rust"]);
const RUST_RAW_STRING = /b?r(#*)"/y;
const C_FAMILY = new Set(["js", "swift", "c", "kotlin", "rust", "css"]);
const REGEX_AFTER_WORDS = new Set(["return", "typeof", "case", "do", "else", "in", "of", "new", "delete", "void", "throw", "instanceof", "yield", "await"]);

function scanSource(src, lang, embedded = false, codeInStrings = true) {
  const n = src.length;
  const comments = [];
  const strings = [];
  const regexes = [];
  let i = 0;
  let regexOk = true;

  const lineComment = () => {
    const start = i;
    while (i < n && src[i] !== "\n") i++;
    comments.push([start, i]);
  };
  const blockComment = () => {
    const start = i;
    if (NESTED_COMMENTS.has(lang)) {
      let depth = 0;
      while (i < n) {
        if (src.startsWith("/*", i)) {
          depth++;
          i += 2;
        } else if (src.startsWith("*/", i)) {
          depth--;
          i += 2;
          if (!depth) break;
        } else i++;
      }
    } else {
      const end = src.indexOf("*/", i + 2);
      if (end < 0 && embedded) return false;
      i = end < 0 ? n : end + 2;
    }
    comments.push([start, i]);
    return true;
  };
  const quoted = (quote, multiline = false) => {
    const start = ++i;
    while (i < n && src[i] !== quote && (multiline || src[i] !== "\n")) i += src[i] === "\\" ? 2 : 1;
    strings.push({ start, end: Math.min(i, n), embedded: false, holes: [] });
    i++;
  };
  const delimited = (open, close) => {
    const start = i + open;
    const end = src.indexOf(close, start);
    const stop = end < 0 ? n : end;
    strings.push({ start, end: stop, embedded: false, holes: [] });
    i = stop + close.length;
  };
  const rawCString = () => {
    const open = src.indexOf("(", i);
    const delimiter = src.slice(i + 1, open);
    const close = `)${delimiter}"`;
    const start = open + 1;
    const end = src.indexOf(close, start);
    const stop = end < 0 ? n : end;
    strings.push({ start, end: stop, embedded: true, holes: [] });
    i = stop + close.length;
  };
  const template = () => {
    const start = ++i;
    const holes = [];
    while (i < n && src[i] !== "`") {
      if (src[i] === "\\") {
        i += 2;
      } else if (src[i] === "$" && src[i + 1] === "{") {
        const hole = i;
        i += 2;
        code("}");
        i++;
        holes.push([hole, i]);
      } else i++;
    }
    strings.push({ start, end: Math.min(i, n), embedded: true, holes });
    i++;
  };
  const swiftString = () => {
    let hashes = 0;
    while (src[i] === "#") {
      hashes++;
      i++;
    }
    const multiline = src.startsWith('"""', i);
    i += multiline ? 3 : 1;
    const start = i;
    const close = (multiline ? '"""' : '"') + "#".repeat(hashes);
    const escape = "\\" + "#".repeat(hashes);
    const holes = [];
    while (i < n) {
      if (src.startsWith(escape, i)) {
        const after = i + escape.length;
        if (src[after] === "(") {
          const hole = i;
          i = after + 1;
          code(")");
          i++;
          holes.push([hole, i]);
        } else i = after + 1;
        continue;
      }
      if (src.startsWith(close, i) || (!multiline && src[i] === "\n")) break;
      i++;
    }
    strings.push({ start, end: Math.min(i, n), embedded: multiline, holes });
    i += src.startsWith(close, i) ? close.length : 1;
  };
  const regex = () => {
    const start = i++;
    let inClass = false;
    while (i < n && src[i] !== "\n") {
      const c = src[i];
      if (c === "\\") {
        i += 2;
        continue;
      }
      i++;
      if (c === "[") inClass = true;
      else if (c === "]") inClass = false;
      else if (c === "/" && !inClass) break;
    }
    while (i < n && /[a-z]/.test(src[i])) i++;
    regexes.push([start, i]);
  };
  const code = (closer) => {
    let depth = 0;
    let lineBreak = false;
    while (i < n) {
      const c = src[i];
      const next = src[i + 1];
      if (/\s/.test(c)) {
        if (/[\r\n\u2028\u2029]/.test(c)) lineBreak = true;
        i++;
        continue;
      }
      if (lang !== "css" && c === "/" && next === "/" && (embedded ? /^$|[\s;{}(),]/.test(src[i - 1] ?? "") : src[i - 1] !== ":")) {
        lineComment();
        continue;
      }
      if (c === "/" && next === "*" && blockComment()) {
        lineBreak ||= /[\r\n\u2028\u2029]/.test(src.slice(comments.at(-1)[0], i));
        continue;
      }
      if (lang === "js" && (c === "+" || c === "-") && next === c) {
        regexOk ||= lineBreak;
        lineBreak = false;
        i += 2;
        continue;
      }
      lineBreak = false;
      if (lang === "kotlin" && src.startsWith('"""', i)) {
        delimited(3, '"""');
        continue;
      }
      if (lang === "rust") {
        RUST_RAW_STRING.lastIndex = i;
        const raw = RUST_RAW_STRING.exec(src);
        if (raw && !/[\w$]/.test(src[i - 1] ?? "")) {
          delimited(raw[0].length, `"${raw[1]}`);
          continue;
        }
        if (c === '"') {
          quoted('"', true);
          continue;
        }
        if (c === "'") {
          if (src[i + 1] === "\\" || src[i + 2] === "'") quoted("'");
          else i++;
          continue;
        }
      }
      if (lang === "swift") {
        if (c === '"' || (c === "#" && /^#+"/.test(src.slice(i, i + 8)))) {
          swiftString();
          continue;
        }
      } else if (c === '"' || c === "'") {
        if (lang === "c" && c === '"' && /(?:^|[^\w])(?:u8|u|U|L)?R$/.test(src.slice(Math.max(0, i - 4), i))) rawCString();
        else quoted(c);
        regexOk = false;
        continue;
      } else if (lang === "js" && c === "`") {
        template();
        regexOk = false;
        continue;
      } else if (lang === "js" && c === "/") {
        if (regexOk && !closesJsxTag(src, i)) {
          regex();
          regexOk = false;
        } else {
          i++;
          regexOk = true;
        }
        continue;
      }
      if (/[\w$]/.test(c)) {
        const start = i;
        while (i < n && /[\w$]/.test(src[i])) i++;
        regexOk = REGEX_AFTER_WORDS.has(src.slice(start, i));
        continue;
      }
      if (closer && depth === 0 && c === closer) return;
      if (c === "(" || c === "[" || c === "{") depth++;
      else if (c === ")" || c === "]" || c === "}") depth--;
      regexOk = !(c === ")" || c === "]" || c === "}" || (c === ">" && src[i - 1] !== "="));
      i++;
    }
  };

  code(null);
  const codeAndStrings = blank(src, comments);
  const firstCode = codeAndStrings.search(/\S/);
  const header = comments.filter(([, end]) => firstCode < 0 || end <= firstCode);
  const licensed = header.some(([start, end]) => LICENSE_HEADER.test(src.slice(start, end)));
  const stray = comments.filter(
    (range) => !(licensed && header.includes(range)) && !TOOL_DIRECTIVE.test(src.slice(range[0], range[1])),
  );
  for (const s of strings) {
    if (!s.embedded || !codeInStrings) continue;
    const text = withoutHoles(src, s).replace(/\\([\s\S])/g, (_, ch) => (ch === "\\" ? "  " : ` ${ch}`));
    for (const [start, end] of scanSource(text, "js", true).stray) stray.push([s.start + start, s.start + end]);
  }
  return { comments, strings, regexes, stray, codeAndStrings };
}

function closesJsxTag(src, slash) {
  let before = slash - 1;
  while (before >= 0 && /\s/.test(src[before])) before--;
  return src[before] === "<";
}

function withoutHoles(src, { start, end, holes }) {
  let text = "";
  let at = start;
  for (const [holeStart, holeEnd] of holes) {
    text += src.slice(at, holeStart) + src.slice(holeStart, holeEnd).replace(/[^\n]/g, "0");
    at = holeEnd;
  }
  return text + src.slice(at, end);
}

function blank(src, ranges) {
  const sorted = ranges.filter(([s, e]) => e > s).sort((a, b) => a[0] - b[0]);
  let out = "";
  let at = 0;
  for (const [start, end] of sorted) {
    if (end <= at) continue;
    const from = Math.max(start, at);
    out += src.slice(at, from) + src.slice(from, end).replace(/[^\n]/g, " ");
    at = end;
  }
  return out + src.slice(at);
}

function stringContentRanges({ start, end, holes }) {
  const ranges = [];
  let at = start;
  for (const [holeStart, holeEnd] of holes) {
    ranges.push([at, holeStart]);
    at = holeEnd;
  }
  ranges.push([at, end]);
  return ranges;
}

const LANGUAGES = [
  [/\.(?:[cm]?[jt]sx?)$|(?:^|\/)(?:tsconfig[\w.-]*|jsconfig)\.json$|\.jsonc$/, "js"],
  [/\.swift$/, "swift"],
  [/\.(?:h|hh|hpp|c|cc|cpp|m|mm|mojom|java)$/, "c"],
  [/\.(?:kts?|gradle)$/, "kotlin"],
  [/\.rs$/, "rust"],
  [/\.css$/, "css"],
  [/\.(?:sh|bash|zsh)$/, "shell"],
  [/\.ps[dm]?1$/, "powershell"],
  [/\.py$/, "python"],
  [/\.ya?ml$/, "yaml"],
  [/\.toml$/, "toml"],
  [/\.gni?$/, "gn"],
  [/(?:^|\/)(?:Podfile|Gemfile|Fastfile|Brewfile)$|\.(?:rb|podspec)$/, "ruby"],
  [/(?:^|\/)Dockerfile(?:\.[\w-]+)?$/, "docker"],
  [/\.html?$/, "html"],
  [/\.astro$/, "astro"],
  [/\.xml$/, "xml"],
];
const SHEBANG_LANGUAGES = [
  [/^#!.*\b(?:ba|z|da|k)?sh\b/, "shell"],
  [/^#!.*\bpython[\d.]*\b/, "python"],
  [/^#!.*\b(?:node|bun|deno)\b/, "js"],
  [/^#!.*\bpwsh\b/, "powershell"],
  [/^#!.*\bruby\b/, "ruby"],
];
const EXTENSIONLESS = /(?:^|\/)[^/.]+$/;

function languageOf(path, src = "") {
  for (const [pattern, lang] of LANGUAGES) if (pattern.test(path)) return lang;
  if (EXTENSIONLESS.test(path) && src.startsWith("#!")) {
    const shebang = src.slice(0, src.indexOf("\n") >>> 0);
    for (const [pattern, lang] of SHEBANG_LANGUAGES) if (pattern.test(shebang)) return lang;
  }
  return null;
}

const count = (text, pattern) => (text.match(pattern) || []).length;

const JS_RESTARTED_LOOP = /\bAnimated\s*\.\s*loop\s*\(\s*Animated\s*\.\s*(?:sequence|parallel|stagger)\s*\(/g;
const ENV_READ =
  /\b(?:secure_)?getenv\s*\(|processInfo(?:\]\s*|\s*\.\s*)environment\b|ProcessInfo\s*\(\s*\)\s*\.\s*environment\b|\bprocess\s*\.\s*env\b|\bbase::Environment\b/g;
const CEF_NAME = /(?<![A-Za-z])(?:[Cc]ef|CEF)(?![a-z])|(?<=[a-z0-9_])(?:Cef|CEF)(?![a-z])/g;
const LEGACY_BRAND = /netnyahoo/gi;
const LEGACY_PREFIX = /\bNN[A-Z][a-z]\w*/g;
const APP_SIDE_OBJC_FILE = /^(?:AC[A-Z]|ArdiaCore[A-Z])\w*\.(?:h|m|mm|swift)$/;
const APP_SIDE_OBJC_CLASS =
  /@(?:interface|implementation|protocol)\s+(?:AC[A-Z]|ArdiaCore[A-Z])\w*\b(?!\s*[(;])|(?<!@)\b(?:class|struct|enum|protocol|actor|typealias)\s+(?:AC[A-Z]|ArdiaCore[A-Z])\w*|@objc\(\s*(?:AC[A-Z]|ArdiaCore[A-Z])\w*\s*\)/g;
const MODULE_FILE = /^[a-z][A-Za-z0-9]*(?:\.(?:web|native|macos|ios|windows|linux|win|mac|desktop))?\.(?:ts|mjs)$/;
const TEST_NAME = /^[A-Za-z][A-Za-z0-9]*\.test\.mjs$/;

function envReads(path, src, code) {
  const exempt = ENGINE_ENV_READS[path] ?? [];
  let found = 0;
  for (const match of code.matchAll(ENV_READ)) {
    const lineStart = src.lastIndexOf("\n", match.index) + 1;
    const lineEnd = src.indexOf("\n", match.index);
    if (!exempt.includes(src.slice(lineStart, lineEnd < 0 ? src.length : lineEnd).trim())) found++;
  }
  return found;
}

const HASH_SCANNERS = {
  shell: scanShell,
  powershell: scanPowerShell,
  python: scanPython,
  yaml: scanYaml,
  toml: (src) => scanHashSimple(src, "toml"),
  gn: (src) => scanHashSimple(src, "gn"),
  ruby: (src) => scanHashSimple(src, "ruby"),
  docker: (src) => scanHashSimple(src, "docker"),
};

function directiveOf(lang) {
  if (C_FAMILY.has(lang)) return TOOL_DIRECTIVE;
  if (lang === "html" || lang === "astro" || lang === "xml") return MARKUP_DIRECTIVE;
  return HASH_DIRECTIVE;
}

const EXECUTABLE_YAML = /^\.github\/workflows\/[^/]+\.ya?ml$|(?:^|\/)action\.ya?ml$/;

function scanFile(src, lang, { embedded = false, codeInStrings = true, helpPrinters = new Set(), path = "" } = {}) {
  if (C_FAMILY.has(lang)) {
    const scanned = scanSource(src, lang, false, codeInStrings);
    const code = blank(scanned.codeAndStrings, scanned.strings.flatMap(stringContentRanges));
    const exempt = embedded ? () => false : helpExempt(lang, src, scanned, helpPrinters);
    return { ...scanned, stray: scanned.stray.filter((range) => !exempt(range)), code, parts: [{ lang, src, code, codeAndStrings: scanned.codeAndStrings, strings: scanned.strings, regexes: scanned.regexes }] };
  }
  const isMarkup = lang === "html" || lang === "astro" || lang === "xml";
  const scanned = isMarkup ? scanMarkup(src, lang) : lang === "yaml" ? scanYaml(src, { executable: EXECUTABLE_YAML.test(path) }) : HASH_SCANNERS[lang](src);
  const commentRanges = lang === "python" ? [...scanned.comments, ...scanned.docstrings] : scanned.comments;
  const codeAndStrings = blank(src, commentRanges);
  const code = blank(codeAndStrings, scanned.strings.map((s) => [s.start, s.end]));
  const exempt = embedded ? () => false : helpExempt(lang, src, { ...scanned, code, codeAndStrings }, helpPrinters);
  const shebang = src.startsWith("#!") ? [[0, src.indexOf("\n") >>> 0]] : [];
  const firstCode = embedded ? -1 : blank(codeAndStrings, shebang).search(/\S/);
  const header = commentRanges.filter(([, end]) => firstCode < 0 || end <= firstCode);
  const licensed = !embedded && header.some(([start, end]) => LICENSE_HEADER.test(src.slice(start, end)));
  const directive = directiveOf(lang);
  const stray = commentRanges.filter(
    (range) => !exempt(range) && !(licensed && header.includes(range)) && !directive.test(src.slice(range[0], range[1]).trim()),
  );
  const parts = isMarkup ? [] : [{ lang, src, code, codeAndStrings, strings: scanned.strings }];
  for (const part of scanned.embedded ?? []) {
    const inner = scanFile(part.text, part.lang, { embedded: true });
    for (const [start, end] of inner.stray) stray.push([embeddedToSource(part, start), embeddedToSource(part, end)]);
    parts.push(...inner.parts);
  }
  return { strings: scanned.strings, stray, codeAndStrings, code, parts };
}

const SLEEP_COUNTERS = {
  shell: (part) => shellSleeps(part.code),
  powershell: (part) => powershellSleeps(part.code),
  python: (part) => pythonSleeps(part.code),
};
const SKIP_HINT = /\b(?:skip|todo|only|disabled|ignore|Ignore|Disabled|xfail|expectedFailure)\b/;
const NO_SLEEP_RULE = /^(?:infra\/|scripts\/dev\/agent\/await$)/;
const HOUSE_TEST_FILE = /(?:^|\/)(?:test|androidTest|tests?)\/|(?:^|\/)test_[^/]*\.py$|_test\.py$/;

function skipMarkers(path, src, lang, parts) {
  if (ACCEPTED_RISK_LISTS.includes(path)) return listMarkers(path, src).map((marker) => resolveMarker(src, marker));
  if (!lang || !SKIP_HINT.test(src)) return [];
  const isTest = TEST_FILE.test(path) || HOUSE_TEST_FILE.test(path);
  const markers = [];
  for (const part of parts) {
    if (part.src !== src) continue;
    if (lang === "js" && isTest) markers.push(...jsSkipMarkers(src, part.code, part.strings, part.codeAndStrings));
    else if (lang === "python") markers.push(...pythonSkipMarkers(src, part.code, part.strings));
    else if (lang === "swift") markers.push(...swiftSkipMarkers(src, part.code, part.strings));
    else if (lang === "rust" || ((lang === "kotlin" || (lang === "c" && path.endsWith(".java"))) && isTest)) markers.push(...annotationSkipMarkers(src, part.code, part.strings, lang));
  }
  return markers.map((marker) => resolveMarker(src, marker));
}

function countInShell(part, count, depth = 0) {
  let found = count(part.code);
  if (depth < 4) for (const script of shellInlineScripts(part)) found += countInShell(scanFile(script, "shell", { embedded: true }).parts[0], count, depth + 1);
  return found;
}

const ENDS_WHAT_KEEPS_RUNNING = "scripts/lib/end-soon.mjs";
const processExits = ({ code, regexes }) => [...blank(code, regexes).matchAll(/(?<![\w$.])process\s*\.\s*exit\s*\(/g)].length;

const NODE_EVAL = /(?:\bnode|\$\{?\w+\}?)"?(?:[ \t]+(?:--input-type[ \t]+(?!-)[^\s;&|]+|-[^\s'"]+))*?[ \t]+(?:-e|--eval|-p|-pe|--print)(?:[ \t]+|=)(?:'([^']*)'|"((?:\\[\s\S]|[^"\\])*)")/g;

function* nodeCodeInShell({ code, codeAndStrings, strings }, depth = 0) {
  const nested = [];
  for (const { kind, redirect, start, end } of strings) {
    if (kind !== "heredoc") continue;
    const line = code.slice(code.lastIndexOf("\n", redirect) + 1, redirect);
    const prefix = line.slice(1 + Math.max(line.lastIndexOf(";"), line.lastIndexOf("&"), line.lastIndexOf("|")));
    const command = codeAndStrings.slice(redirect - prefix.length, redirect);
    const body = codeAndStrings.slice(start, end);
    if (/\bnode\b/.test(command)) yield body;
    else if (depth < 4 && /\b(?:ba|da|k|z)?sh\b/.test(command)) {
      nested.push([start, end]);
      yield* nodeCodeInShell(scanFile(body, "shell", { embedded: true }).parts[0], depth + 1);
    }
  }
  const joined = blank(codeAndStrings, nested).replace(/\\\r?\n/g, (pair, at) => code[at] === "\\" ? "" : pair);
  for (const [, plain, quoted] of joined.matchAll(NODE_EVAL)) yield plain ?? quoted.replace(/\\\r?\n/g, "").replace(/\\(["$`\\])/g, "$1");
}

function houseRules(path, src, lang, parts, add, markers) {
  if (CHECKER_FILES.has(path)) return;
  if (!NO_SLEEP_RULE.test(path)) {
    const isTest = TEST_FILE.test(path);
    let sleeps = 0;
    for (const part of parts) {
      if (part.lang === "js") sleeps += isTest && part.src === src ? jsSleeps(part.code, part.codeAndStrings) : 0;
      else sleeps += SLEEP_COUNTERS[part.lang]?.(part) ?? 0;
    }
    add("bare-sleep", path, sleeps);
  }
  if (/^scripts\/release\/[^/]+\.test\.mjs$/.test(path)) {
    for (const part of parts) if (part.lang === "js" && part.src === src) add("test-folder", path, [...part.code.matchAll(/\bmkdtemp(?:Sync)?\s*\(/g)].length);
  }
  if (TEST_FILE.test(path)) {
    for (const part of parts) {
      if (part.lang !== "js") continue;
      add("bash-rc", path, jsRcShells(part.code, part.codeAndStrings));
      add("exit-output", path, jsOutputReadAtExit(part.code, part.codeAndStrings));
    }
  }
  if (!TEST_FILE.test(path) && path !== ENDS_WHAT_KEEPS_RUNNING) {
    for (const part of parts) {
      if (part.lang === "js") add("process-exit", path, processExits(part));
      if (part.lang === "shell") for (const text of nodeCodeInShell(part)) add("process-exit", path, processExits(scanFile(text, "js", { embedded: true })));
    }
  }
  for (const part of parts) {
    if (part.lang !== "shell") continue;
    add("mkdir-lock", path, countInShell(part, shellMkdirLocks));
    add("mktemp-cd", path, countInShell(part, shellUncheckedFolders));
  }
  const found = skipMarkers(path, src, lang, parts);
  add("expiring-skip", path, found.filter((marker) => !marker.date).length);
  markers?.push(...found.filter((marker) => marker.date || marker.never || marker.invalid).map((marker) => ({ ...marker, path })));
}

const GENERATED_MARK = /^(?:#!.*\n)?\W{0,4}(?:@generated|(?:auto-?)?generated (?:by|from|with)\b|do not edit\b)/i;
const SOURCES_HELP = /^\s*(?:source|\.)\s+[^\n;]*?([\w.-]+\.sh)\b/gm;
const PRINTS_CALLERS_HEADER = /\b(?:sed|head|awk|grep|tail)\b[^\n]*["']?\$0\b/;

function helpPrintersOf(files) {
  const printers = new Set();
  for (const [path, src] of files) if (/\.sh$/.test(path) && !src.startsWith("#!") && PRINTS_CALLERS_HEADER.test(src)) printers.add(posix.basename(path));
  return printers;
}

const lineCount = (src) => (src.length ? src.split("\n").length - (src.endsWith("\n") ? 1 : 0) : 0);
const isGenerated = (path, src) => !inStructuralScope(path) && GENERATED_MARK.test(src.slice(0, 300));

function checkFile(path, src, add, markers, helpPrinters = new Set()) {
  const lang = languageOf(path, src);
  const structural = inStructuralScope(path);
  if (lang && isGenerated(path, src)) return;
  if (!lang) {
    if (ACCEPTED_RISK_LISTS.includes(path)) houseRules(path, src, null, [], add, markers);
    return;
  }
  const isTest = TEST_FILE.test(path);
  const isDeclaration = path.endsWith(".d.ts");
  const inApp = path.startsWith(APP_SRC);
  const base = posix.basename(path);
  const sourced = new Set([...src.matchAll(SOURCES_HELP)].map((match) => match[1]).filter((name) => helpPrinters.has(name)));
  const { stray, codeAndStrings, code, parts } = scanFile(src, lang, { codeInStrings: structural, helpPrinters: sourced, path });
  add("comments", path, stray.length);
  if (lang === "swift" && path.startsWith("apps/ios/")) add("iphone-app-storage", path, count(code, /@(?:SwiftUI\.)?AppStorage\b/g));
  if (lang === "docker") {
    const stages = new Set(["scratch"]);
    for (const [, image, alias] of src.matchAll(/^[ \t]*FROM[ \t]+(?:--platform=\S+[ \t]+)?(\S+)(?:[ \t]+AS[ \t]+(\S+))?/gim)) {
      if (!stages.has(image.toLowerCase()) && !/@sha256:[a-f0-9]{64}$/.test(image)) add("docker-digest", path, 1);
      if (alias) stages.add(alias.toLowerCase());
    }
  }
  houseRules(path, src, lang, parts, add, markers);
  if (ANDROID_SOURCE.test(path) && !HOUSE_TEST_FILE.test(path) && lineCount(src) > SIZE_CAP.native) add("size", path, 1);
  if (!structural) return;

  if (isTest || isDeclaration) {
    if (inApp && isTest && base.endsWith(".test.mjs") && !TEST_NAME.test(base)) add("file-names", path, 1);
    return;
  }

  const lines = lineCount(src);
  const isJs = /\.tsx?$/.test(path) && (inApp || /^packages\/[^/]+\/src\//.test(path));
  const isNative = /\.(?:swift|h|m|mm|cc|mojom|js)$/.test(path) && !ONE_INJECTED_SCRIPT.has(path);
  if ((isJs && lines > SIZE_CAP.js) || (isNative && lines > SIZE_CAP.native)) add("size", path, 1);
  if (isJs) add("native-loops", path, count(code, JS_RESTARTED_LOOP));

  if (!LAUNCH_CONFIG.some((allowed) => allowed.test(path))) add("env", path, envReads(path, src, code));

  let naming = count(codeAndStrings, CEF_NAME);
  if (!MIGRATION_FILE.test(path)) naming += count(codeAndStrings, LEGACY_BRAND) + count(code, LEGACY_PREFIX);
  if (/^packages\/[^/]+\/ios\//.test(path)) naming += (APP_SIDE_OBJC_FILE.test(base) ? 1 : 0) + count(code, APP_SIDE_OBJC_CLASS);
  add("naming", path, naming);

  if (!inApp || !/\.(?:tsx?|mjs)$/.test(path)) return;

  if (!MODULE_FILE.test(base)) add("file-names", path, 1);
}

const AGENT_DOC_FILES = ["AGENTS.md", "**/AGENTS.md", ".agents/guides/*.md"];
const DOC_REPO_PATH = /(?:^|[\s(=])((?:crates|scripts|apps|packages|engine|spec|infra|extras|assets|tools|\.agents|\.github|\.claude\/skills|third_party(?!\/llvm-build))\/[^\s`'"(),:;]+)/g;
const DOC_FENCE_OPEN = /^\s*(`{3,}|~{3,})(.*)$/;
const DOC_GLOB_OR_PLACEHOLDER = /[*?<>{}$]|\.\.\.|\[[^\]/]+\]/;
const UNTRACKED_DOC_PATHS = new Set(["scripts/.notary.env", "assets/phonon/THIRD_PARTY_NOTICES.txt"]);

function docRepoPaths(src) {
  const found = [];
  let fence = null;
  const lines = src.split("\n");
  for (let index = 0; index < lines.length; index++) {
    const line = lines[index];
    if (fence) {
      const trimmed = line.trim();
      if (trimmed.length >= fence.len && [...trimmed].every((ch) => ch === fence.char)) fence = null;
      continue;
    }
    const open = line.match(DOC_FENCE_OPEN);
    if (open && !(open[1][0] === "`" && open[2].includes("`"))) {
      fence = { char: open[1][0], len: open[1].length };
      continue;
    }
    for (const span of line.matchAll(/`([^`\n]+)`/g)) {
      for (const match of span[1].matchAll(DOC_REPO_PATH)) {
        const candidate = match[1].replace(/#.*$/, "").replace(/:\d+.*$/, "").replace(/[.,)]+$/, "").replace(/\/$/, "");
        if (DOC_GLOB_OR_PLACEHOLDER.test(candidate)) continue;
        found.push({ line: index + 1, path: candidate });
      }
    }
  }
  return found;
}

function gitTrackedIndex(repoRoot) {
  const listed = spawnSync("git", ["-C", repoRoot, "ls-files", "-z"], { maxBuffer: 1 << 30 });
  if (listed.status !== 0) return { files: new Set(), dirs: new Set() };
  const deletedResult = spawnSync("git", ["-C", repoRoot, "ls-files", "-d", "-z"], { maxBuffer: 1 << 30 });
  const deleted = new Set(deletedResult.status === 0 ? deletedResult.stdout.toString().split("\0").filter(Boolean) : []);
  const files = new Set();
  const dirs = new Set();
  for (const file of listed.stdout.toString().split("\0")) {
    if (!file || deleted.has(file)) continue;
    files.add(file);
    let parent = posix.dirname(file);
    while (parent !== "." && !dirs.has(parent)) {
      dirs.add(parent);
      parent = posix.dirname(parent);
    }
  }
  return { files, dirs };
}

function deadAgentDocPaths(repoRoot, docs) {
  const { files, dirs } = gitTrackedIndex(repoRoot);
  const existsInRepo = (candidate) => files.has(candidate) || dirs.has(candidate) || existsSync(repoRoot + candidate);
  const dead = [];
  for (const [docPath, src] of docs) {
    const dir = posix.dirname(docPath);
    for (const { line, path } of docRepoPaths(src)) {
      if (UNTRACKED_DOC_PATHS.has(path)) continue;
      const existsAtRoot = existsInRepo(path);
      const existsRelative = dir !== "." && !docPath.startsWith(".agents/") && existsInRepo(posix.join(dir, path));
      if (!existsAtRoot && !existsRelative) dead.push(`${docPath}:${line} -> ${path}`);
    }
  }
  return dead;
}

function agentDocFiles() {
  const tracked = git(["ls-files", "-z", "--", ...AGENT_DOC_FILES]).toString().split("\0").filter(Boolean);
  const untracked = git(["ls-files", "-z", "--others", "--exclude-standard", "--", ...AGENT_DOC_FILES]).toString().split("\0").filter(Boolean);
  return [...new Set([...tracked, ...untracked])]
    .sort()
    .filter((path) => existsSync(REPO + path) && lstatSync(REPO + path).isFile())
    .map((path) => [path, readFileSync(REPO + path, "utf8")]);
}

function git(args, input) {
  const result = spawnSync("git", args, { cwd: REPO, input, maxBuffer: 1 << 30 });
  if (result.status !== 0) throw new Error(`git ${args.join(" ")}: ${result.stderr}`);
  return result.stdout;
}

const CONVENTIONS_TEST = "tools/checks/conventions/conventions.test.mjs";
const CHECKER_FILES = new Set([CONVENTIONS_TEST, "tools/checks/conventions/houseRules.mjs", "tools/checks/conventions/scanners.mjs"]);
const NOT_OURS = [
  /(?:^|\/)node_modules\//,
  /(?:^|\/)(?:pnpm-lock\.yaml|[\w-]+\.lock|gradlew(?:\.bat)?)$/,
  /(?:^|\/)fixtures\//,
];

const inStructuralScope = (path) => SCOPE_FILE.test(path) && SOURCE_FILE.test(path) && !GENERATED.has(path) && path !== CONVENTIONS_TEST;

function scannedPaths(paths) {
  const vendored = paths.filter((path) => /(?:^|\/)(?:LICEN[CS]E|COPYING)(?:\.[\w-]+)?$/.test(path) && path.includes("/")).map((path) => posix.dirname(path) + "/");
  const ours = (path) => !vendored.some((dir) => path.startsWith(dir)) && !NOT_OURS.some((pattern) => pattern.test(path)) && !GENERATED.has(path);
  return paths.filter(
    (path) =>
      inStructuralScope(path) ||
      ACCEPTED_RISK_LISTS.includes(path) ||
      (path !== CONVENTIONS_TEST && ours(path) && (languageOf(path) !== null || EXTENSIONLESS.test(path))),
  );
}

function workingTreeFiles() {
  const paths = git(["ls-files", "-z", "--cached", "--others", "--exclude-standard"]).toString().split("\0").filter(Boolean);
  return scannedPaths([...new Set(paths)])
    .filter((path) => existsSync(REPO + path) && lstatSync(REPO + path).isFile())
    .map((path) => [path, readFileSync(REPO + path, "utf8")]);
}

function committedFiles(rev, keep = () => true) {
  const fromHead = rev !== null;
  const listing = fromHead ? ["ls-tree", "-r", "-z", rev] : ["ls-files", "-s", "-z"];
  const entries = git(listing)
    .toString()
    .split("\0")
    .filter(Boolean)
    .map((line) => {
      const tab = line.indexOf("\t");
      const meta = line.slice(0, tab);
      const path = line.slice(tab + 1);
      const fields = meta.split(" ");
      return [path, fields[fromHead ? 2 : 1], fields[0]];
    })
    .filter(([, , mode]) => mode !== "120000")
  const wanted = new Set(scannedPaths(entries.map(([path]) => path)));
  const picked = entries.filter(([path]) => wanted.has(path) && keep(path));
  const batch = git(["cat-file", "--batch"], picked.map(([, sha]) => sha).join("\n") + "\n");
  const files = [];
  let at = 0;
  for (const [path] of picked) {
    const headerEnd = batch.indexOf(10, at);
    const size = Number(batch.toString("utf8", at, headerEnd).split(" ")[2]);
    files.push([path, batch.toString("utf8", headerEnd + 1, headerEnd + 1 + size)]);
    at = headerEnd + 1 + size + 1;
  }
  return files;
}

function importedCliSources() {
  const tree = "cf2d670a847ed652615ad85a7f799be12cf27879";
  const result = spawnSync("git", ["ls-tree", "-rz", tree], { cwd: REPO, env: { ...process.env, GIT_NO_LAZY_FETCH: "1" } });
  if (result.status !== 0) return new Map();
  return new Map(result.stdout.toString().split("\0").filter(Boolean).map((entry) => {
    const [meta, path] = entry.split("\t");
    return ["plugins/cli/" + path, meta.split(" ")[2]];
  }));
}

function matchesImport(blobs, path, src) {
  if (!blobs.has(path)) return false;
  const blob = createHash("sha1").update(`blob ${Buffer.byteLength(src)}\0`).update(src).digest("hex");
  return blobs.get(path) === blob;
}

function findViolations(files, markers = null, only = null) {
  const found = Object.fromEntries(RULES.map((rule) => [rule, {}]));
  const add = (rule, path, n) => {
    if (n > 0) found[rule][path] = (found[rule][path] ?? 0) + n;
  };
  const helpPrinters = helpPrintersOf(files);
  const imported = files.some(([path]) => path.startsWith("plugins/cli/")) ? importedCliSources() : new Map();
  const upstreamRules = new Set(["bare-sleep", "exit-output", "process-exit", "mktemp-cd"]);
  const checkImported = (rule, path, count) => {
    if (!upstreamRules.has(rule)) add(rule, path, count);
  };
  for (const [path, src] of files) {
    if (only && !only.has(path)) continue;
    checkFile(path, src, matchesImport(imported, path, src) ? checkImported : add, markers, helpPrinters);
  }
  return found;
}

const todayUtc = () => new Date().toISOString().slice(0, 10);

function breaches(markers) {
  return markers
    .filter((marker) => marker.never || marker.invalid)
    .map((marker) =>
      marker.never
        ? `  ${marker.path}:${marker.line} .only, which never belongs in a commit`
        : `  ${marker.path}:${marker.line} ${marker.kind} until ${marker.invalid}, which isn't a date (YYYY-MM-DD) with an @owner`,
    );
}

function lapsed(markers, today) {
  return markers
    .filter((marker) => !marker.never && !marker.invalid && marker.date < today)
    .map((marker) => ({ path: marker.path, line: marker.line, text: `${marker.kind} for @${marker.owner} expired ${marker.date}: fix it, or move the date with the owner's OK` }));
}

const annotation = ({ path, line, text }) => `::warning file=${path},line=${line}::${text}`;

function expirySummary(failing, warnings) {
  const lines = ["## Expiring skips", ""];
  if (!failing.length && !warnings.length) lines.push("Every dated skip, todo, quarantine and accepted risk is in date.");
  if (warnings.length) lines.push("Past their date (a warning, not a failure):", "", ...warnings.map(({ path, line, text }) => `- \`${path}:${line}\` ${text}`), "");
  if (failing.length) lines.push("Failing (`.only`, or a date that isn't one):", "", ...failing.map((entry) => `- \`${entry.trim()}\``), "");
  return lines.join("\n") + "\n";
}

const sorted = (found) =>
  Object.fromEntries(RULES.map((rule) => [rule, Object.fromEntries(Object.entries(found[rule] ?? {}).sort(([a], [b]) => (a < b ? -1 : 1)))]));
const total = (entries = {}) => Object.values(entries).reduce((sum, n) => sum + n, 0);

function compare(baseline, found, only = null) {
  const problems = [];
  for (const rule of RULES) {
    const lines = [];
    const paths = new Set([...Object.keys(baseline[rule] ?? {}), ...Object.keys(found[rule])].filter((path) => !only || only.has(path)));
    for (const path of [...paths].sort()) {
      const was = baseline[rule]?.[path] ?? 0;
      const now = found[rule][path] ?? 0;
      if (now > was) lines.push(`  new    ${path}: ${now}${was ? ` (baseline ${was})` : ""}`);
      else if (now < was) lines.push(`  fixed  ${path}: ${now} (baseline ${was}), lower or remove its baseline entry`);
    }
    if (lines.length) problems.push(`${rule} (${lines.length})`, ...lines);
  }
  return problems;
}

function scoreboard(found) {
  return RULES.map((rule) => `${rule} ${Object.keys(found[rule]).length} files / ${total(found[rule])}`).join(", ");
}

function report(found) {
  for (const rule of RULES) {
    console.log(`${rule}: ${Object.keys(found[rule]).length} files, ${total(found[rule])} violations`);
    for (const [path, n] of Object.entries(found[rule])) console.log(`  ${path}: ${n}`);
  }
}

function writeBaseline(fromHead, force) {
  const found = sorted(findViolations(committedFiles(fromHead ? "HEAD" : null)));
  let previous = null;
  try {
    previous = JSON.parse(git(["show", `HEAD:${BASELINE_PATH}`]).toString());
  } catch {}
  if (previous) {
    const grown = RULES.filter((rule) => rule in previous && total(found[rule]) > total(previous[rule]));
    const movedOutOfOldLayout = total(found.layout) < total(previous.layout);
    const refused = grown.filter((rule) => !(rule === "imports" && movedOutOfOldLayout));
    for (const rule of RULES) {
      const added = Object.keys(found[rule]).filter((path) => !(path in (previous[rule] ?? {})));
      console.log(`${rule}: ${total(previous[rule])} -> ${total(found[rule])}${added.length ? `, new entries: ${added.join(", ")}` : ""}`);
    }
    if (refused.length && !force) {
      console.error(`Refusing to write: ${refused.join(", ")} grew. Fix the new violations, or pass --force with the owner's OK.`);
      process.exit(1);
    }
  } else report(found);
  writeFileSync(REPO + BASELINE_PATH, JSON.stringify(found, null, 2) + "\n");
  console.log(`Wrote ${BASELINE_PATH} from ${fromHead ? "HEAD" : "the git index"}: ${scoreboard(found)}`);
}

const fromHead = ARGS.includes("--from-head");
if (ARGS.includes("--expired")) {
  const markers = [];
  findViolations(workingTreeFiles().filter(([path, src]) => ACCEPTED_RISK_LISTS.includes(path) || SKIP_HINT.test(src)), markers);
  const failing = breaches(markers);
  const warnings = lapsed(markers, todayUtc());
  for (const warning of warnings) console.log(annotation(warning));
  if (failing.length) console.log(`Failing, .only or a date that isn't one:\n${failing.join("\n")}`);
  if (!failing.length && !warnings.length) console.log(`No skip, todo, quarantine or accepted risk is past its date (${markers.length} dated).`);
  const summary = flagValue("--summary");
  if (summary) appendFileSync(summary, expirySummary(failing, warnings));
  process.exitCode = failing.length ? 1 : 0;
} else if (ARGS.includes("--write-baseline")) {
  writeBaseline(fromHead, ARGS.includes("--force"));
} else if (ARGS.includes("--show")) {
  const helpPrinters = helpPrintersOf(workingTreeFiles());
  for (const path of ARGS.slice(ARGS.indexOf("--show") + 1)) {
    const src = readFileSync(REPO + path, "utf8");
    const lang = languageOf(path, src);
    if (!lang || isGenerated(path, src)) continue;
    const sourced = new Set([...src.matchAll(SOURCES_HELP)].map((match) => match[1]).filter((name) => helpPrinters.has(name)));
    for (const [start, end] of scanFile(src, lang, { codeInStrings: inStructuralScope(path), helpPrinters: sourced, path }).stray) {
      const line = src.slice(0, start).split("\n").length;
      console.log(`${path}:${line}: ${src.slice(start, end).split("\n")[0].slice(0, 160)}`);
    }
  }
} else if (ARGS.includes("--report")) {
  const rev = FROM_COMMIT ?? (fromHead ? "HEAD" : null);
  const files = rev ? committedFiles(rev, (path) => !ONLY || ONLY.has(path) || /\.sh$/.test(path)) : workingTreeFiles();
  const found = sorted(findViolations(files, null, ONLY));
  report(found);
  const problems = compare(JSON.parse(repoFile(BASELINE_PATH)), found, ONLY);
  console.log(problems.length ? `\nAgainst the baseline:\n${problems.join("\n")}` : "\nMatches the baseline.");
  process.exitCode = problems.length ? 1 : 0;
} else {
  const violationsOf = (path, src) => {
    const found = {};
    checkFile(path, src, (rule, _, n) => {
      if (n > 0) found[rule] = (found[rule] ?? 0) + n;
    });
    return found;
  };
  test("PDD Kit's Verus trust reasons and proof test markers are tool-read directives", () => {
    assert.deepEqual(violationsOf("crates/hello/src/lib.rs", "// TRUSTED: the build applies it\nimpl Clone for A {}\n// TRUSTED(From<u8>): widening\nimpl From<u8> for A {}\n/// pdd_spot: one plus one is two.\nfn spot() {}\n"), {});
    assert.deepEqual(violationsOf("crates/hello/src/lib.rs", "// TRUSTED\n// trusted: lower case\n/// pdd_spotted\nfn f() {}\n"), { comments: 3 });
  });
  test("iOS preferences use the settings bridge even with a qualified SwiftUI attribute", () => {
    const path = "apps/ios/App/Reader.swift";
    assert.deepEqual(violationsOf(path, '@AppStorage("reader.step") var step = 2\n@SwiftUI.AppStorage("reader.serif") var serif = true'), { "iphone-app-storage": 2 });
    assert.deepEqual(violationsOf(path, 'let description = "@AppStorage"'), {});
  });
  test("a Swift package manifest's tools version line is a compiler directive", () => {
    assert.deepEqual(violationsOf("packages/phone/ios/PhoneSync/Package.swift", "// swift-tools-version:6.2\nimport PackageDescription\n"), {});
    assert.deepEqual(violationsOf("packages/phone/ios/PhoneSync/Package.swift", "// swift-tools-version:6.2\n// a note\nimport PackageDescription\n"), { comments: 1 });
  });

  for (const path of [
    "apps/ios/ArdiaUI/Sources/ArdiaWeb/Research/Fetch/ResearchProxy.swift",
  ]) {
    test(`ResearchProxy listener binds IPv4 loopback without acceptLocalOnly in ${path}`, () => {
      const { code } = scanFile(repoFile(path), "swift");
      assert.doesNotMatch(code, /\.\s*acceptLocalOnly\b/);
      assert.match(
        code,
        /\b(\w+)\.requiredLocalEndpoint = \.hostPort\(host: \.ipv4\(\.loopback\), port: \.any\)\s+let \w+ = try NWListener\(using: \1\)/,
      );
    });
  }

  test("an iPhone test's time limit fails instead of handing back what arrived so far as a success (#15539)", () => {
    const succeeds = (text) => swiftTimeoutSucceeds(scanFile(text, "swift").code);
    for (const text of [
      "queue.asyncAfter(deadline: .now() + 3) { reader.finishWithBuffer() }",
      "queue.asyncAfter(deadline: t) { lock.withLock { if once.take() { continuation.resume(returning: buffer) } } }",
      "queue.asyncAfter(deadline: clock.next(delay(for: .seconds(3))), execute: { lock.withLock { if once.take() { reader.finishWithBuffer() } } })",
      "queue.asyncAfter(deadline: .now() + 3) {\n  if once.take() { continuation.resume(returning: buffer) }\n}",
      "queue.asyncAfter(deadline: .now() + 3) { reader.finish(.success(buffer)) }",
      "queue.asyncAfter(deadline: t, execute: { reader.finishWithBuffer() })",
    ]) assert.ok(succeeds(text), text);
    for (const text of [
      "queue.asyncAfter(deadline: .now() + .seconds(30)) { reader.finish(.failure(timeout)) }",
      "queue.asyncAfter(deadline: .now() + 3) {\n  if once.take() { continuation.resume(throwing: timeout) }\n}",
      "queue.asyncAfter(deadline: .now() + 3) { continuation.resume() }\nreader.finishWithBuffer()",
      "queue.asyncAfter(deadline: .now() + 3) { connection.cancel() }",
      "queue.asyncAfter(deadline: t) { stream.finish(throwing: e) }",
      "queue.asyncAfter(deadline: t) { lock.withLock { if once.take() { reader.finish(.failure(timeout)) } } }\nreader.finishWithBuffer()",
      "queue.asyncAfter(deadline: t) { continuation.resume(with: Result.failure(e)) }",
      "queue.asyncAfter(deadline: t, execute: item)\nif isDone() { reader.finishWithBuffer() }",
    ]) assert.ok(!succeeds(text), text);
    const files = git(["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "apps/ios/*.swift"]).toString().split("\0").filter((path) => path.includes("/Tests/") && existsSync(REPO + path));
    assert.ok(files.length > 5);
    assert.deepEqual(files.filter((path) => succeeds(readFileSync(REPO + path, "utf8"))), [], "finish with a timeout error when the limit expires");
  });

  test("a closing JSX tag doesn't hide a comment after it", () => {
    assert.deepEqual(violationsOf("packages/phone/src/Hello.tsx", "<Text>Hello</Text>; // comment\n"), { comments: 1 });
  });
  test("a loop around a sequence, parallel or stagger counts; a loop of one timing doesn't", () => {
    const loop = (body) => violationsOf("packages/phone/src/Pulse.tsx", `import { Animated } from "react-native";\n${body}\n`);
    assert.deepEqual(loop("Animated.loop(Animated.sequence([a, b])).start();"), { "native-loops": 1 });
    assert.deepEqual(loop("Animated.loop(\n  Animated.parallel([a, b]),\n).start();"), { "native-loops": 1 });
    assert.deepEqual(loop("Animated.loop(Animated.stagger(9, [a, b]));"), { "native-loops": 1 });
    assert.deepEqual(loop("Animated.loop(a).start();"), {});
    assert.deepEqual(loop("Animated.sequence([a, b]).start();"), {});
  });
  test("a forward declaration of the engine's ArdiaCore classes isn't an app-side class", () => {
    assert.deepEqual(violationsOf("packages/hello/ios/HelloWindow.h", "@class ArdiaCoreTab;\n"), {});
    assert.deepEqual(violationsOf("packages/hello/ios/HelloWindow.h", "@interface ArdiaCoreHello : NSObject\n@end\n"), { naming: 1 });
  });
  test("only the engine's named environment reads are exempt", () => {
    const delegate = "engine/ardiacore/src/ardia/core/ac_main_delegate.cc";
    const policy = "engine/chromium/src/chrome/browser/ardia/ac_scripts_policy.cc";
    const create = "  std::unique_ptr<base::Environment> env = base::Environment::Create();\n";
    assert.deepEqual(violationsOf(delegate, create), {});
    assert.deepEqual(violationsOf(delegate, `${create}  const char* port = getenv("PORT");\n`), { env: 1 });
    assert.deepEqual(violationsOf(policy, '    if (const char* home = getenv("HOME")) {\n'), {});
    assert.deepEqual(violationsOf(policy, '    const char* user = getenv("USER");\n'), { env: 1 });
    assert.deepEqual(violationsOf("engine/chromium/src/chrome/browser/ardia/ac_other.cc", '    if (const char* home = getenv("HOME")) {\n'), { env: 1 });
  });
  const house = (path, src) => {
    const found = violationsOf(path, src);
    return { comments: found.comments ?? 0, sleeps: found["bare-sleep"] ?? 0, skips: found["expiring-skip"] ?? 0 };
  };
  test("a test's bash spawn with a bare env literal must pass --norc", () => {
    const rc = (src, path = "scripts/ci/hello.test.mjs") => violationsOf(path, src)["bash-rc"] ?? 0;
    assert.equal(rc(`spawnSync("bash", ["-ec", 'f() { (:); }\\n' + step], { env: { A: "1" }, encoding: "utf8" });\n`), 1);
    assert.equal(rc('spawnSync("/bin/bash", ["-c", s], {\n  encoding: "utf8",\n  env: { HOME: dir, PATH: p },\n});\n'), 1);
    assert.equal(rc('spawnSync("bash", ["--norc", "-ec", step], { env: { A: "1" } });\n'), 0);
    assert.equal(rc('spawnSync("bash", ["-c", s], { env: { ...process.env, A: "1" } });\n'), 0);
    assert.equal(rc('spawnSync("bash", ["-c", s], { env, encoding: "utf8" });\n'), 0);
    assert.equal(rc('spawnSync("sh", ["-c", s], { env: { A: "1" } });\n'), 0);
    assert.equal(rc('spawnSync("bash", ["-c", s], { env: { A: "1" } });\n', "scripts/ci/hello.mjs"), 0);
  });
  test("a test that collects a child's output and waits only for its exit counts (#16938)", () => {
    const early = (wait, path = "scripts/ci/hello.test.mjs", listener = "(chunk) => (stderr += chunk)") =>
      violationsOf(path, `test("a", async () => {\n  const child = spawn("a");\n  let stderr = "";\n  child.stderr.on("data", ${listener});\n  ${wait}\n  assert.match(stderr, /b/);\n});\n`)["exit-output"] ?? 0;
    assert.equal(early('await once(child, "exit");'), 1);
    assert.equal(early('const ended = once(child, "exit").then(([code]) => ({ code, stderr }));'), 1);
    assert.equal(early('await new Promise((done) => child.on("exit", done));'), 1);
    assert.equal(early('await once(child, "close");'), 0);
    assert.equal(early('child.once("exit", note);\n  await once(child, "close");'), 0);
    assert.equal(violationsOf("scripts/ci/hello.test.mjs", 'async function run() {\n  const child = spawn("a");\n  let said = "";\n  const closed = once(child, "close");\n  await new Promise((done) => {\n    child.stdout.on("data", (chunk) => {\n      said += chunk;\n    });\n    child.once("exit", () => closed.then(done));\n  });\n}\n')["exit-output"] ?? 0, 0);
    const beside = (body) => `describe("all", () => {\nasync function other() {\n  const child = spawn("b");\n  await once(child, "close");\n}\n${body}\n});\n`;
    assert.equal(violationsOf("scripts/ci/hello.test.mjs", beside('function start() {\n  const child = spawn("a");\n  let said = "";\n  child.stderr.on("data", (chunk) => {\n    said += chunk;\n  });\n  return once(child, "exit").then(() => said);\n}'))["exit-output"], 1, "another helper's close doesn't count");
    const nested = (wait) => `async function run() {\n  const child = spawn("a");\n  let stderr = "";\n  child.stderr.on("data", (chunk) => (stderr += chunk));\n  async function other() {\n    const child = spawn("b");\n    await once(child, "close");\n  }\n  await once(child, "${wait}");\n  return stderr;\n}\n`;
    assert.equal(violationsOf("scripts/ci/hello.test.mjs", nested("exit"))["exit-output"], 1, "nor does a nested helper's own child");
    assert.equal(violationsOf("scripts/ci/hello.test.mjs", nested("close"))["exit-output"] ?? 0, 0);
    assert.equal(early('const reap = async () => {\n    const child = spawn("b");\n    await once(child, "exit");\n  };\n  await once(child, "close");'), 0, "a nested helper's exit isn't this child's");
    assert.equal(early('await once(other, "exit");\n  await finished(child);'), 0);
    assert.equal(early('await once(child, "exit");', "scripts/ci/hello.test.mjs", "() => armed()"), 0);
    assert.equal(early('await once(child, "exit");', "scripts/ci/hello.mjs"), 0);
  });
  test("division after a postfix update leaves later process exits visible", () => {
    const exits = (body) => violationsOf("scripts/hello.mjs", body)["process-exit"] ?? 0;
    for (const value of ["n++", "n--", "a[i] ++", "obj.n--"]) {
      assert.equal(exits(value + " / 2; process.exit(1);"), 1, value);
    }
    assert.equal(exits("n++ + /process.exit(1)/.test(s);"), 0);
    assert.equal(exits("++n; --n; const r = /process.exit(1)/;"), 0);
  });
  test("an update after a line break can start with a regex operand", () => {
    for (const gap of ["\n", "\r\n", "\u2028", "\u2029", " /*\n*/ "]) {
      for (const op of ["++", "--"]) {
        const code = "let n = 1; n" + gap + op + "/process.exit(1)/.lastIndex;";
        assert.equal(violationsOf("scripts/hello.mjs", code)["process-exit"] ?? 0, 0, code);
      }
    }
  });
  test("single-quoted Node programs keep escaped newlines", () => {
    assert.equal(violationsOf("scripts/hello.sh", "node -e '// note \\\nprocess.exit(1)'")["process-exit"], 1);
  });
  test("shell heredocs can contain Node commands with their own heredocs", () => {
    const program = "node -e 'process.exit(1)'\nnode <<JS\nprocess.exit(1)\nJS\n";
    assert.equal(violationsOf("scripts/hello.sh", "bash <<'BASH'\n" + program + "BASH\n")["process-exit"], 2);
  });
  test("continued Node eval commands in shell heredocs count exactly once", () => {
    const exits = (body) => violationsOf("scripts/hello.sh", "bash <<'BASH'\n" + body + "\nBASH\n")["process-exit"] ?? 0;
    const continued = "node \\\n  -e 'process.exit(1)'";
    assert.equal(exits(continued), 1);
    assert.equal(exits("node -e 'process.exit(1)'\n" + continued), 2);
    assert.equal(exits("sh <<'SH'\n" + continued + "\nSH"), 1);
    assert.equal(exits("node -e '// note \\\nprocess.exit(1)'"), 1);
    assert.equal(exits("# node -e 'process.exit(1)'"), 0);
  });
  test("Node heredocs accept shell word punctuation and quoted option separators", () => {
    for (const word of ["END+JS", "END:JS", "END/JS", "JS"]) {
      const body = "node --title='a;b&c|d' <<" + word + "\nprocess.exit(1);\n" + word + "\n";
      assert.equal(violationsOf("scripts/hello.sh", body)["process-exit"], 1, body);
    }
  });
  test("Node eval options and continued commands expose their script to the exit check", () => {
    const exits = (body) => violationsOf("scripts/hello.sh", body)["process-exit"] ?? 0;
    for (const command of ["node --eval=", "node --input-type module -e ", "node \\\n  -e ", "node --input-type commonjs \\\n --eval="]) {
      assert.equal(exits(command + "'process.exit(1)'"), 1, command);
      assert.equal(exits(command + "'console.log(\"process.exit(1)\")'"), 0, command);
    }
    assert.equal(exits("node file.js -e 'process.exit(1)'"), 0);
    assert.equal(exits("node\n-e 'process.exit(1)'"), 0);
  });
  test("Node heredocs end only on their full delimiter line", () => {
    const exits = (body) => violationsOf("scripts/hello.sh", body)["process-exit"] ?? 0;
    for (const header of ["<<'END-JS'", "<<END-JS", '<<"END-JS"']) {
      assert.equal(exits("node " + header + "\nprocess.exit(1);\nEND-JS\n"), 1, header);
    }
    assert.equal(exits("node <<'JS'\nJS.toString();\nprocess.exit(1);\nJS\n"), 1);
    assert.equal(exits("node <<-JS\n\tJS.extra();\n\tprocess.exit(1);\n\tJS\n"), 1);
    assert.equal(exits("node <<JS\nJS\nprintf 'process.exit(1)'\nJS\n"), 0);
    assert.equal(exits("cat <<'END-JS'\nprocess.exit(1);\nEND-JS\n"), 0);
    assert.equal(exits("node -v; cat <<JS\nprocess.exit(1);\nJS\n"), 0);
  });
  test("process.exit counts outside tests, since it can freeze Node 24 for good (#19083)", () => {
    const exits = (path, body) => violationsOf(path, body)["process-exit"] ?? 0;
    assert.equal(exits("scripts/hello.mjs", "if (bad) process.exit(1);\nprocess . exit();\n"), 2);
    assert.equal(exits("apps/bot/src/hello.ts", "process.exit(0);\n"), 1);
    assert.equal(exits("scripts/hello.mjs", 'process.exitCode = 1;\nprocess.on("exit", done);\nconst text = "process.exit(1)";\nconst matcher = /process.exit(1)/;\nmy.process.exit(1);\n'), 0);
    assert.equal(exits("scripts/hello.mjs", "if (/^a$/.test(b)) process.exit(1);\n"), 1);
    assert.equal(exits("scripts/hello.test.mjs", "process.exit(0);\n"), 0);
    assert.equal(exits(ENDS_WHAT_KEEPS_RUNNING, "process.exit(0);\n"), 0);
    const shell = (body) => exits("scripts/hello.sh", `${body}\n`);
    for (const body of [
      "node -e 'if (bad) process.exit(1);' <in",
      'node --no-warnings --eval "process.exit(\\"$a\\" ? 0 : 1)"',
      '"$node" -p "process.exit(1)"',
      "node --input-type=module - <<'JS'\nprocess.exit(1);\nJS",
      "cat <<'BASH'\nnode -e 'process.exit(1)'\nBASH",
    ]) assert.equal(shell(body), 1, body);
    for (const body of [
      "# node -e 'process.exit(1)'",
      "printf '%s\\n' 'process.exit(1)'",
      "node -e 'console.log(\"process.exit(1)\")'",
      'node -e "console.log(\\"process.exit(1)\\")"',
      "node -e 'const a = /process.exit(1)/;'",
      "grep -e 'process.exit(1)' a",
      "node -e 'process.exitCode = 1'",
    ]) assert.equal(shell(body), 0, body);
    assert.equal(exits(".github/workflows/hello.yml", 'jobs:\n  a:\n    steps:\n      - run: node -e "process.exit(1)"\n'), 1);
  });
  test("a shell lock taken with a bare mkdir counts, since a SIGKILLed holder leaves it behind (#12194)", () => {
    const locks = (src) => violationsOf("scripts/hello.sh", `#!/bin/bash\n${src}`)["mkdir-lock"] ?? 0;
    assert.equal(locks('until mkdir "$lock" 2>/dev/null; do\n  sleep 0.1\ndone\n'), 1);
    assert.equal(locks('while ! mkdir "$lock"; do (( SECONDS < 9 )) || exit 1; done\n'), 1);
    assert.equal(locks('if ! mkdir "$lock" 2>/dev/null; then\n  exit 1\nfi\n'), 1);
    assert.equal(locks('if [[ -n "$a" ]]; then :; elif mkdir "$lock"; then :; fi\n'), 1);
    assert.equal(locks('if ! mkdir -p "$out"; then exit 1; fi\n'), 0);
    assert.equal(locks('mkdir "$dir"\nmkdir -p "$out" || exit 1\n'), 0);
    assert.equal(locks('lockf -s -k -t 60 "$out/.swap.lockf" mv "$a" "$b"\n'), 0);
  });
  test("a release test that makes its own temporary folder counts, since testFolder deletes it at the end (#14622)", () => {
    const own = (src, path = "scripts/release/hello.test.mjs") => violationsOf(path, src)["test-folder"] ?? 0;
    assert.equal(own('const dir = mkdtempSync(join(tmpdir(), "hello-"));\n'), 1);
    assert.equal(own('const dir = await mkdtemp(join(tmpdir(), "hello-"));\nconst more = fs.mkdtempSync(dir);\n'), 2);
    assert.equal(own('import { mkdtempSync } from "node:fs";\nconst dir = testFolder("hello-");\nconst text = "mkdtempSync(";\n'), 0);
    assert.equal(own('const dir = mkdtempSync("a");\n', "scripts/lib/hello.test.mjs"), 0);
    assert.equal(own('const dir = mkdtempSync("a");\n', "scripts/release/hello.mjs"), 0);
  });
  test("a cd straight into mktemp's output counts, since a failed mktemp leaves the script in the checkout (#14590)", () => {
    const folders = (src, path = "scripts/hello.sh") => violationsOf(path, `#!/bin/bash\n${src}`)["mktemp-cd"] ?? 0;
    assert.equal(folders('work="$(cd "$(mktemp -d "${TMPDIR:-/tmp}/ac-x.XXXXXX")" && pwd -P)"\n'), 1);
    assert.equal(folders("work=$(cd $(mktemp -d) && pwd)\n"), 1);
    assert.equal(folders('cd -P -- "$(umask 077 && mktemp -d)"\n'), 1);
    assert.equal(folders("cd `mktemp -d`\n"), 1);
    assert.equal(folders(`bash -c 'pushd "$(mktemp -d)"'\n`), 1);
    assert.equal(folders("jobs:\n  a:\n    steps:\n      - run: |\n          cd \"$(mktemp -d)\"\n", ".github/workflows/hello.yml"), 1);
    assert.equal(folders('made="$(mktemp -d "$TMPDIR/ac-x.XXXXXX")" || exit 1\nwork="$(cd "${made:?}" && pwd -P)" || exit 1\n'), 0);
    assert.equal(folders('cd "$(dirname "$0")"\nwork="$(mktemp -d)"\n'), 0);
    assert.equal(folders('cd "$root" && work=$(mktemp -d)\n'), 0);
  });
  test("a bare mkdir lock counts inside a bash -c or sh -c script and as a silenced mkdir that branches (#12208)", () => {
    const locks = (src, path = "scripts/hello.sh") => violationsOf(path, `#!/bin/bash\n${src}`)["mkdir-lock"] ?? 0;
    assert.equal(locks(`script='\n  if mkdir "$1" 2>/dev/null; then exit 0; fi\n  exit 1\n'\nflock -w 10 "$x" bash -c "$script" _ "$lock"\n`), 1);
    assert.equal(locks(`  local script\n  script='until mkdir "$1"; do :; done'\n  lockf -s -t 10 "$x" bash -c "$script"\n`), 1);
    assert.equal(locks(`sh -c 'while ! mkdir "$0"; do :; done' "$lock"\n`), 1);
    assert.equal(locks(`/bin/bash -euc "if mkdir \\"\\$1\\"; then :; fi" _ "$lock"\n`), 1);
    assert.equal(locks(`bash -c "\${inner}"\ninner="if mkdir x; then :; fi"\n`), 1);
    assert.equal(locks('mkdir "$lock" 2>/dev/null && printf "%s\\n" "$$" > "$lock/pid"\n'), 1);
    assert.equal(locks('mkdir "$lock" 2>/dev/null || exit 1\n'), 1);
    assert.equal(locks('mkdir "$dir" 2>/dev/null || true\nmkdir "$dir" 2>/dev/null || :\n'), 0);
    assert.equal(locks('mkdir "$target" && : >"$target/marker" || return 1\nmkdir "$staged" || fail "no"\n'), 0);
    assert.equal(locks(`script='mkdir -p "$1" && touch "$1/a"'\nbash -c "$script" _ "$out"\n`), 0);
    assert.equal(locks(`printf '%s' 'if mkdir x; then :; fi'\nnote='if mkdir y; then :; fi'\n`), 0);
    assert.equal(locks("jobs:\n  a:\n    steps:\n      - run: |\n          bash -c 'if mkdir \"$L\"; then :; fi'\n", ".github/workflows/hello.yml"), 1);
  });
  test("bash spawned over a socket stdin with no SHLVL sources ~/.bashrc unless --norc", (t) => {
    const home = mkdtempSync(`${tmpdir()}/bash-rc-`);
    t.after(() => rmSync(home, { recursive: true, force: true }));
    writeFileSync(`${home}/.bashrc`, "echo sourced >&2\n");
    const run = (args) => spawnSync("bash", [...args, "-c", "true"], { env: { HOME: home, PATH: process.env.PATH }, encoding: "utf8" }).stderr;
    assert.equal(run([]), "sourced\n");
    assert.equal(run(["--norc"]), "");
  });
  test("a shell # starts a comment only at a word start, outside quotes, heredocs and expansions", () => {
    const src = [
      "#!/bin/bash",
      "# a note",
      `echo "$#" "\${#items[@]}" 'a # b' "c # d" http://host/#frag $'e # f' $((16#ff))`,
      "echo hi # trailing",
      "cat <<'EOF'",
      "# inside a heredoc",
      "EOF",
      "x=$(echo a#b)",
      "# shellcheck disable=SC2086",
      "",
    ].join("\n");
    assert.equal(house("scripts/hello.sh", src).comments, 2);
  });
  test("the leading block a script prints as its --help is exempt, and only that block", () => {
    const sed = ["#!/bin/bash", "# Usage: hello.sh <dir>", "# Prints hello.", "", "# stray", 'case "${1:-}" in -h) sed -n \'2,/^$/p\' "$0"; exit 0 ;; esac', ""].join("\n");
    assert.equal(house("scripts/hello.sh", sed).comments, 1);
    const awk = ["#!/bin/bash", "# Usage: hello.sh", "help() {", "  awk 'NR == 1 { next } /^#/ { print; next } { exit }' \"$0\"", "}", "# stray", ""].join("\n");
    assert.equal(house("scripts/hello.sh", awk).comments, 1);
    const awkField = ["#!/bin/bash", "# Not help", "awk '{ print $0 }' list", ""].join("\n");
    assert.equal(house("scripts/hello.sh", awkField).comments, 1);
    const silent = ["#!/bin/bash", "# Not help", 'head -n 2 "$0" >/dev/null', ""].join("\n");
    assert.equal(house("scripts/hello.sh", silent).comments, 1);
    const echoed = ["#!/bin/bash", "# Not help", 'echo head "$0"', ""].join("\n");
    assert.equal(house("scripts/hello.sh", echoed).comments, 1);
    const length = ["#!/usr/bin/env node", "// Not help", 'import { readFileSync } from "node:fs";', 'console.log(readFileSync(new URL(import.meta.url), "utf8").length);', ""].join("\n");
    assert.equal(house("scripts/hello.mjs", length).comments, 1);
    const misuse = ["#!/bin/bash", "# Usage: hello.sh before|after", '[ "${1:-}" = before ] || { sed -n \'2,2p\' "$0"; exit 64; }', ""].join("\n");
    assert.equal(house("scripts/hello.sh", misuse).comments, 0);
    const bre = ["#!/bin/sh", "# Usage: hello.sh", "(", "case \"$1\" in -h) sed -n '2,/^($/p' \"$0\" ;; esac", "# stray", ""].join("\n");
    assert.equal(house("scripts/hello.sh", bre).comments, 1);
    const aliased = ["#!/bin/bash", "# Usage: hello.sh <a>", "#", "#   more help", "set -u", 'here=$(cd "$(dirname "$0")" && pwd)', 'self=$here/$(basename "$0")', "help() { sed -n '2,/^set -u/p' \"$self\" | sed '$d'; }", "# stray", ""].join("\n");
    assert.equal(house("scripts/hello.sh", aliased).comments, 1);
    const wide = ["#!/bin/sh", "# Usage: hello.sh", "echo hi", "# stray", 'case "$1" in -h) sed -n \'2,$p\' "$0" ;; esac', ""].join("\n");
    assert.equal(house("scripts/hello.sh", wide).comments, 1);
    const bytes = ["#!/usr/bin/env node", "// Not help", 'import { readFileSync } from "node:fs";', 'if (process.argv.includes("--help")) console.log(readFileSync(new URL(import.meta.url), "utf8").length);', ""].join("\n");
    assert.equal(house("scripts/hello.mjs", bytes).comments, 1);
    const sliced = ["#!/usr/bin/env node", "// Usage: hello", "// not printed", 'import { readFileSync } from "node:fs";', 'if (process.argv.includes("--help")) console.log(readFileSync(new URL(import.meta.url), "utf8").split("\\n").slice(1, 2).map((l) => l.replace(/^\\/\\/ ?/, "")).join("\\n"));', ""].join("\n");
    assert.equal(house("scripts/hello.mjs", sliced).comments, 1);
    const commented = ["#!/usr/bin/env node", "// Not help", 'import { readFileSync } from "node:fs";', 'if (process.argv.includes("--help")) {', '  // console.log(readFileSync(import.meta.filename, "utf8"));', '  console.log("usage: hello");', "}", ""].join("\n");
    assert.equal(house("scripts/hello.mjs", commented).comments, 2);
    const pyCommented = ["#!/usr/bin/env python3", "# Not help", "import sys", "if '--help' in sys.argv:", "    # print(open(__file__).read())", "    print('usage: hello')", ""].join("\n");
    assert.equal(house("scripts/hello.py", pyCommented).comments, 2);
    const unread = ["#!/usr/bin/env node", "// Not help", 'import { readFileSync } from "node:fs";', "const self = readFileSync(new URL(import.meta.url), \"utf8\").length;", ""].join("\n");
    assert.equal(house("scripts/hello.mjs", unread).comments, 1);
    const alias = ["#!/usr/bin/env node", "// Usage: hello", 'const here = fileURLToPath(import.meta.url);', "const help = () => {", '  const lines = readFileSync(here, "utf8").split("\\n");', '  console.log(lines.filter((l) => l.startsWith("//")).join("\\n"));', "};", ""].join("\n");
    assert.equal(house("scripts/dev/agent/hello", alias).comments, 0);
    const js = ["#!/usr/bin/env node", "// Usage: hello.mjs", "// Says hello.", 'import { readFileSync } from "node:fs";', "if (process.argv.includes(\"--help\")) console.log(readFileSync(new URL(import.meta.url), \"utf8\").split(\"\\n\").filter((l) => l.startsWith(\"//\")).join(\"\\n\"));", "// stray", ""].join("\n");
    assert.equal(house("scripts/hello.mjs", js).comments, 1);
    const ps = ["<#", ".SYNOPSIS", "Says hello.", "#>", "#Requires -Version 7", "Write-Host hi # stray", ""].join("\n");
    assert.equal(house("scripts/hello.ps1", ps).comments, 1);
  });
  test("Python comments and docstrings count, except the docstring printed as --help and type or lint directives", () => {
    const body = ['x = "# not"  # noqa: E501', "y = 1  # type: ignore", "def f():", '    """Doc."""', '    return f"{x}#"  # why', ""];
    assert.equal(house("scripts/hello.py", ["#!/usr/bin/env python3", '"""Usage: hello.py"""', ...body].join("\n")).comments, 3);
    assert.equal(house("scripts/hello.py", ["#!/usr/bin/env python3", '"""Usage: hello.py"""', "import sys", "print(__doc__)", ...body].join("\n")).comments, 2);
    assert.equal(house("scripts/hello.py", ['s = ("a"', '     "b")', 'call("""x""")', ""].join("\n")).comments, 0);
  });
  test("YAML comments count, and a run block is scanned as the shell it runs in", () => {
    const workflow = [
      "on: push",
      "jobs:",
      "  a:",
      "    steps:",
      "      - run: |",
      "          # a step note",
      '          echo "#x" a#b',
      "          cat <<EOF",
      "          # heredoc text",
      "          EOF",
      '      - name: "a # b"',
      "        run: echo hi # trailing",
      "      - shell: pwsh",
      "        run: |",
      '          $a = "x`"#y"',
      "          Start-Sleep -Seconds 1",
      "      - uses: actions/github-script@0000000000000000000000000000000000000000",
      "        with:",
      "          script: |",
      "            // a script note",
      "            core.info('#ok')",
      "      - name: Notes",
      "        description: >",
      "          # plain text, not a comment",
      "",
    ].join("\n");
    assert.deepEqual(house(".github/workflows/hello.yml", workflow), { comments: 3, sleeps: 1, skips: 0 });
    assert.equal(house(".github/workflows/hello.yml", 'message: abc:"xyz # actual\nother: x\n').comments, 1);
    assert.equal(house(".github/workflows/hello.yml", "jobs:\n  a:\n    steps:\n      - run: sleep 1 # why\n").sleeps, 1);
    const defaults = ["defaults:", "  run:", "    shell: pwsh", "jobs:", "  a:", "    steps:", "      - run: |", '          $x = "a#b"', "          Start-Sleep -Seconds 1", ""].join("\n");
    assert.deepEqual(house(".github/workflows/hello.yml", defaults), { comments: 0, sleeps: 1, skips: 0 });
    const later = ["jobs:", "  a:", "    steps:", "      - run: Start-Sleep -Seconds 1", "      - run: \"sleep 1\"", "      - uses: actions/github-script@0000000000000000000000000000000000000000", "        with:", "          script: return 1; // why", "defaults:", "  run:", "    shell: pwsh", ""].join("\n");
    assert.deepEqual(house(".github/workflows/hello.yml", later), { comments: 1, sleeps: 1, skips: 0 });
    assert.equal(house("apps/hello/config.yml", "description: &help |\n  # payload text\nother: !tag >\n  # more payload\n").comments, 0);
    assert.deepEqual(house(".github/workflows/hello.yml", 'jobs:\n  a:\n    steps:\n      - name: x\n        env:\n          run: sleep 1\n        run: echo hi\nbody: &body "a # literal fragment"\n'), { comments: 0, sleeps: 0, skips: 0 });
    assert.equal(house(".github/workflows/hello.yml", "jobs:\n  a:\n    steps:\n      - name: x\n        run: sleep 1\n").sleeps, 1);
    assert.deepEqual(house("apps/hello/config.yml", "script: |\n  // a literal\nrun: sleep 1\n"), { comments: 0, sleeps: 0, skips: 0 });
    assert.equal(house(".github/workflows/hello.yml", "jobs:\n  a:\n    steps:\n      - with:\n          script: |\n            // not github-script\n").comments, 0);
    const folded = ["jobs:", "  a:", "    steps:", "      - run: >", "          echo hello", "          sleep 1", ""].join("\n");
    assert.equal(house(".github/workflows/hello.yml", folded).sleeps, 0);
    const windows = ["jobs:", "  a:", "    runs-on: windows-latest", "    steps:", "      - run: Start-Sleep -Seconds 1", ""].join("\n");
    assert.equal(house(".github/workflows/hello.yml", windows).sleeps, 1);
    assert.equal(house(".github/workflows/hello.yml", windows.replace("runs-on: windows-latest", "runs-on:\n      - windows-latest")).sleeps, 1);
    assert.equal(house(".github/workflows/hello.yml", windows.replace("runs-on: windows-latest", "runs-on:\n    - windows-latest")).sleeps, 1);
    assert.equal(house("tools/tasks.yml", "version: 1\nname: tool\nshell: bash\ntasks:\n  run: echo hi\n").sleeps, 0);
    const wide = ["jobs:", "    a:", "        defaults:", "            run:", "                shell: pwsh", "        steps:", "            - run: Start-Sleep 1", ""].join("\n");
    assert.equal(house(".github/workflows/hello.yml", wide).sleeps, 1);
    assert.deepEqual(house(".github/workflows/hello.yml", "jobs:\n# a note\n  a:\n    runs-on: windows-latest\n# another\n    steps:\n      - run: Start-Sleep 1\n"), { comments: 2, sleeps: 1, skips: 0 });
    const emoji = ["jobs:", "  a:", "    steps:", "      - uses: actions/github-script@0000000000000000000000000000000000000000", "        with:", "          script: \"core.info('😀'); // note\"", ""].join("\n");
    assert.equal(house(".github/workflows/hello.yml", emoji).comments, 1);
    assert.equal(house(".github/workflows/hello.yml", 'jobs:\n  a:\n    steps:\n      - run: "echo preparing\\nsleep 1"\n').sleeps, 1);
    const jobs = ["jobs:", "  a:", "    defaults:", "      run:", "        shell: pwsh", "    steps:", "      - run: Start-Sleep 1", "  b:", "    steps:", "      - run: Start-Sleep 1", ""].join("\n");
    assert.equal(house(".github/workflows/hello.yml", jobs).sleeps, 1);
  });
  test("each external Dockerfile base image needs a SHA-256 digest", () => {
    const check = (src) => violationsOf("apps/hello/Dockerfile", src);
    assert.deepEqual(check("FROM node:24-alpine AS builder\nFROM node:24-alpine AS runner"), { "docker-digest": 2 });
    assert.deepEqual(check("from --platform=linux/arm64 node:26@sha256:abc"), { "docker-digest": 1 });
    assert.deepEqual(check("FROM node@sha256:" + "a".repeat(64) + " AS builder\nFROM builder\nFROM scratch"), {});
  });
  test("TOML, GN, Ruby and Dockerfile comments count outside strings", () => {
    assert.equal(house("packages/hello/Cargo.toml", 'name = "a#b" # c\nlit = \'#d\'\n').comments, 1);
    assert.equal(house("engine/hello/BUILD.gn", 'deps = [ "//a:b#c" ]  # why\n').comments, 1);
    assert.equal(house("apps/hello/Podfile", 's.sub(/"\\$\\{X\\}\\/)a/) { "#{$1}b" } # why\n').comments, 1);
    assert.equal(house("apps/hello/tool.rb", "x = <<~TEXT\n  # sample output\nTEXT\ny = %q{#abcdef} # why\nz = %w[a#b c]\n").comments, 1);
    assert.equal(house("apps/hello/tool.rb", "x = <<~'usage'\n  # sample\nusage\nwarn %q{# Example}\n").comments, 0);
    assert.equal(house("apps/hello/tool.rb", "x = <<~text\n  # sample output\ntext\n").comments, 0);
    assert.equal(house("apps/hello/a.xml", "<a><![CDATA[ <!-- not a comment --> ]]></a><!-- real -->\n").comments, 1);
    assert.equal(house("apps/hello/a.xml", "<!-- <![CDATA[ -->\n<a/>\n<!-- real -->\n").comments, 2);
    assert.equal(house("infra/hello/Dockerfile", "# syntax=docker/dockerfile:1\nFROM node\n# a note\nRUN echo a#b\n").comments, 1);
  });
  test("a phone's Kotlin and Java source over the native size cap counts, its tests don't", () => {
    const size = (path, lines) => violationsOf(path, "val a = 1\n".repeat(lines)).size ?? 0;
    assert.equal(size("packages/hello/android/src/main/java/com/hello/Big.kt", 601), 1);
    assert.equal(size("packages/hello/android/src/main/java/com/hello/Big.java", 601), 1);
    assert.equal(size("packages/hello/android/src/main/java/com/hello/Fits.kt", 600), 0);
    assert.equal(size("packages/hello/android/src/test/java/com/hello/BigTest.kt", 601), 0);
    assert.equal(size("packages/hello/android/src/androidTest/java/com/hello/BigTest.kt", 601), 0);
    assert.equal(size("apps/hello/Big.kt", 601), 0);
  });
  test("Kotlin, Rust, CSS and markup comments count, raw strings and lifetimes don't hide them", () => {
    assert.equal(house("apps/hello/Main.kt", 'val s = """// not\n"""\n/* a /* nested */ b */\nval t = "x" // c\n').comments, 2);
    assert.equal(house("packages/hello/src/lib.rs", 'fn a<\'a>(s: &\'a str) { let r = r#"// not "quoted""#; let c = \'"\'; } // c\n/// doc\n#[allow(dead_code)]\n').comments, 2);
    assert.equal(house("packages/hello/src/lib.rs", 'let r = r###########"a"b\n"###########;\n// actual\n').comments, 1);
    assert.equal(house("scripts/hello.sh", "cat <<42\n# payload\n42\necho $(( 1 << 2 )) # c\n").comments, 1);
    assert.equal(house("scripts/hello.sh", 'echo "(("; cat <<EOF\n# payload\nEOF\n(( x = 1 << 3 )) # c\n').comments, 1);
    assert.deepEqual(house("scripts/hello.sh", "cat <<<EOF\n# real\nsleep 1\nEOF\n"), { comments: 1, sleeps: 1, skips: 0 });
    assert.equal(house("apps/hello/a.css", "a { background: url(http://x/y.png); } /* c */\n").comments, 1);
    assert.equal(house("apps/hello/index.html", "<!-- c --><script>// js\nconst a = 1;</script><style>/* css */</style><script type=\"application/json\">{\"a\": \"//\"}</script>\n").comments, 3);
    assert.equal(house("apps/hello/index.html", "<!-- an example: <script>// inside</script> -->\n<p>hi</p>\n").comments, 1);
    assert.equal(house("apps/hello/index.html", "<script data-type=\"application/json\">// js\n</script>\n").comments, 1);
    assert.equal(house("apps/hello/Page.astro", "---\n// front\nconst a = 1;\n---\n<div>{/* jsx */}</div>\n").comments, 2);
  });
  test("license headers, generated files, third-party copies and lockfiles are left alone", () => {
    assert.equal(house("scripts/hello.sh", "#!/bin/bash\n# Copyright 2026 Someone. Licensed MIT.\necho hi\n").comments, 0);
    assert.equal(house("apps/hello/data.ts", "/*! Icons from Lucide (ISC) */\nexport const a = 1;\n").comments, 0);
    assert.equal(house("apps/hello/manifest.js", "// Generated by build.py. Do not edit.\nexport const a = 1; // x\n").comments, 0);
    assert.deepEqual(scannedPaths(["third_party/a/LICENSE", "third_party/a/x.py", "pnpm-lock.yaml", "a/b/fixtures/c.sh", "scripts/x.py", "scripts/tool"]), ["scripts/x.py", "scripts/tool"]);
  });
  test("a sleep counts unless a loop bounds it by a count or a deadline", () => {
    const shell = (body) => house("scripts/hello.sh", `${body}\n`).sleeps;
    assert.equal(shell("for _ in $(seq 1 50); do [ -s f ] && break; sleep 0.1; done"), 0);
    assert.equal(shell("until [ -s f ]; do sleep 1; done"), 1);
    assert.equal(shell("deadline=$((SECONDS + 30))\nuntil [ -s f ] || (( SECONDS > deadline )); do sleep 1; done"), 0);
    assert.equal(shell("while [ $i -lt 10 ]; do sleep 1; i=$((i+1)); done"), 0);
    assert.equal(shell('i=0\nwhile [ "$i" -lt 5 ]; do sleep 1; done'), 1);
    assert.equal(shell("until [ \"$(date +%s)\" -ge \"$end\" ]; do sleep 1; done"), 0);
    assert.equal(shell("for ((;;)); do sleep 1; done"), 1);
    assert.equal(shell("for ((i = 0; i < 5; i++)); do sleep 1; done"), 0);
    assert.equal(shell("for ((i=0; i<5;)); do sleep 1; done"), 1);
    assert.equal(shell("while true; do echo timeout; sleep 1; done"), 1);
    assert.equal(shell('for target in alpha beta; do echo waiting for "$target"; done\nsleep 1'), 1);
    assert.equal(shell('for target in alpha beta; do echo What to do for "$target"; done\nsleep 1'), 1);
    assert.equal(shell('case "$mode" in retry) sleep 1;; esac'), 1);
    assert.equal(shell("if sleep 1; then echo ready; fi\necho sleep 1"), 1);
    assert.equal(shell('x=`sleep 1`\necho "`sleep 2`" \'`sleep 3`\''), 2);
    assert.equal(shell("while true; do\n  (( SECONDS > deadline )) && break\n  sleep 1\ndone"), 0);
    assert.equal(shell('sleep 10\necho "sleep 5" && x && sleep 2'), 2);
    assert.equal(house("scripts/dev/agent/await", "#!/bin/bash\nwhile true; do sleep 1; done\n").sleeps, 0);
    assert.equal(house("infra/hello/run.sh", "while true; do work; sleep 3600; done\n").sleeps, 0);
    const py = (body) => house("scripts/hello.py", `import time\n${body}\n`).sleeps;
    assert.equal(py("for _ in range(5):\n    time.sleep(1)"), 0);
    assert.equal(py("while True:\n    time.sleep(1)"), 1);
    assert.equal(py("n = 0\nwhile n < 5:\n    time.sleep(1)"), 1);
    assert.equal(py("n = 0\nwhile n < 5:\n    time.sleep(1)\n    n += 1"), 0);
    assert.equal(py("end = time.monotonic() + 5\nwhile time.monotonic() < end:\n    time.sleep(0.1)"), 0);
    assert.equal(py("time.sleep(2)"), 1);
    const js = (body) => house("apps/browser/src/state/hello/hello.test.mjs", `${body}\n`).sleeps;
    const helpers = "const wait = (ms) => new Promise((r) => setTimeout(r, ms));\nconst settle = () => new Promise((r) => setTimeout(r, 0));\n";
    assert.equal(js(`${helpers}await wait(50);\nawait settle();\nawait wait(0);`), 1);
    assert.equal(js(`${helpers}for (let i = 0; i < 20 && !ready(); i++) await wait(10);`), 0);
    assert.equal(js(`${helpers}while (!ready()) await wait(10);`), 1);
    assert.equal(js(`${helpers}let i = 0;\nwhile (i < 5) await wait(10);`), 1);
    assert.equal(js(`${helpers}for (let i = 0; i < 5;) await wait(1);`), 1);
    assert.equal(js(`${helpers}while (true) {\n  if (Date.now() > end && ready()) break;\n  await wait(10);\n}`), 1);
    assert.equal(js(`${helpers}while (true) {\n  if (Date.now() > end || ready()) break;\n  await wait(10);\n}`), 0);
    assert.equal(js(`${helpers}let i = 0;\nwhile (i < 5) {\n  await wait(10);\n  i++;\n}`), 0);
    assert.equal(js(`${helpers}while (true) {\n  ready({ timeout: 500 });\n  await wait(1);\n}`), 1);
    assert.equal(js(`${helpers}do {\n  ready();\n} while (retries-- > 0)\nawait wait(1);`), 1);
    assert.equal(js(`${helpers}await wait( 0);\nawait new Promise((r) => setTimeout(r, 0));`), 0);
    assert.equal(js(`${helpers}while (true) {\n  for (let attempts = 0; attempts < 3; attempts++) {\n    if (attempts === 2) break;\n  }\n  await wait(20);\n}`), 1);
    assert.equal(js(`${helpers}do ready(); while (retries-- > 0)\nawait wait(1);`), 1);
    assert.equal(js(`${helpers}while (true) {\n  do { retry(); } while (retries-- > 0);\n  if (ready()) break;\n  await wait(1);\n}`), 1);
    assert.equal(js(`${helpers}do await wait(\n  1\n); while (retries-- > 0);`), 0);
    assert.equal(js(`${helpers}for (const name of names) {\n  test(name, async () => {\n    await wait(5);\n  });\n}`), 1);
    assert.equal(js(`${helpers}for (const name of names) it(name, async () => await wait(5));`), 1);
    assert.equal(js(`${helpers}test("a", async () => {\n  for (let i = 0; i < 5 && !ready(); i++) {\n    if (i) log(i);\n    await wait(5);\n  }\n});`), 0);
    assert.equal(house("scripts/hello.ps1", "for ($i = 0; $i -lt 10; $i++) { Start-Sleep -Seconds 1 }\nwhile ($true) { Start-Sleep 1 }\n").sleeps, 1);
    assert.equal(house("scripts/hello.ps1", "Write-Output Start-Sleep\nGet-Help Start-Sleep\n").sleeps, 0);
    assert.equal(py("while True:\n    for attempt in range(3):\n        if attempt == 2:\n            break\n    time.sleep(1)"), 1);
    assert.equal(shell('out="$(sleep 1; date)"'), 1);
    assert.equal(js(`${helpers}const end = Date.now() + 500;\nwhile (!ready()) {\n  if (Date.now() > end) throw new Error("late");\n  await wait(10);\n}`), 0);
    assert.equal(js('import { setTimeout as delay } from "node:timers/promises";\nawait delay(30);\nawait new Promise((r) => setTimeout(r, 20));'), 2);
    assert.equal(house("apps/browser/src/state/hello/hello.ts", "await sleep(50);\n").sleeps, 0);
  });
  test("an unconditional skip, todo, quarantine or .only needs an owner and an expiry", () => {
    const js = (body) => house("apps/browser/src/state/hello/hello.test.mjs", `${body}\n`).skips;
    assert.equal(js('test("a", { skip: true }, () => {});'), 1);
    assert.equal(js('test("a", { todo: "C5 open, #3569" }, () => {});'), 1);
    assert.equal(js('test("a", { todo: "@alice until 2099-12-31: C5 open, #3569" }, () => {});'), 0);
    assert.equal(js('test("a", { todo: "@alice until 2099-02-30: C5 open" }, () => {});'), 1);
    assert.equal(js('test("a", { todo: "@alice until 2099-01-31.5: C5 open" }, () => {});'), 1);
    assert.equal(js('test("a", { skip: !onMac && "needs a Mac" }, () => {});'), 0);
    assert.equal(js('test("a", { skip: `flaky ${version}` }, () => {});'), 1);
    assert.equal(js('test("a", { skip: "" }, () => {});'), 0);
    assert.equal(js('test("a", {"skip": true}, () => {});\ntest("b", { "only": true }, () => {});'), 2);
    assert.equal(js('test(\n  "a",\n  {\n    timeout: 5,\n    skip: true\n      }, () => {});'), 1);
    assert.equal(js('test("a", () => { const fixture = { todo: "@alice until 2000-01-01" }; check({ skip: true }); });'), 0);
    assert.equal(js('const text = "test(\'a\', { skip: true })";'), 0);
    assert.equal(js('import { skip, only, todo as later } from "node:test";\nskip("broken", fn);\nonly("focused", fn);\nlater("soon");'), 3);
    assert.equal(js('const reason = "known issue";\ntest("a", { skip: reason }, fn);\ntest("b", { skip: enabled }, fn);'), 1);
    assert.equal(js('import test, { only } from "node:test";\nonly("focused", fn);'), 1);
    assert.equal(js('import { test as check } from "node:test";\ncheck.only("focused", fn);\ncheck("a", { skip: true }, fn);'), 2);
    assert.equal(js('import * as nodeTest from "node:test";\nnodeTest.only("a", fn);\nnodeTest.test.skip("b", fn);'), 2);
    assert.equal(js('test["only"]("a", fn);\ndescribe[\'skip\']("b", fn);\nconst text = "test[\'only\'](";'), 2);
    assert.equal(js('const opts = { only: true };\ntest("a", opts, fn);\nconst data = { skip: true };\nuse(data);'), 1);
    assert.equal(js('const run = test.only;\nrun("x", fn);\nconst helper = test.skip;'), 1);
    assert.equal(js('const only = true;\ntest("x", { only }, fn);\nconst skip = "flaky";\ntest("y", { skip }, fn);\nconst todo = false;\ntest("z", { todo }, fn);'), 2);
    assert.equal(house("apps/browser/src/state/hello/hello.test.ts", 'const REASON: string = "flaky";\ntest("a", { skip: REASON }, fn);\n').skips, 1);
    assert.equal(js('test.only("a", () => {});\ndescribe("b", { only: true }, () => {});'), 2);
    assert.equal(js('test.skip("a", () => {});\nit.todo("b");'), 2);
    assert.equal(js('const listing = [ext("b", "Old", { skip: "manifestV2" })];'), 0);
    const py = (body) => house("engine/hello/tests/test_hello.py", `${body}\n`).skips;
    assert.equal(py('@unittest.skip("flaky")\ndef test_a(self): pass'), 1);
    assert.equal(py('@unittest.skip("@bob until 2099-01-01: flaky")\ndef test_a(self): pass'), 0);
    assert.equal(py("@unittest.skipIf(sys.platform != 'linux', 'linux only')\ndef test_a(self): pass"), 0);
    assert.equal(py("@pytest.mark.xfail(sys.platform == 'win32', reason='x')\ndef test_a(): pass"), 0);
    assert.equal(py("@pytest.mark.xfail(reason='x')\ndef test_a(): pass"), 1);
    assert.equal(py("@pytest.mark.xfail(True, reason='x')\ndef test_a(): pass"), 1);
    assert.equal(py("@pytest.mark.xfail(condition=True, reason='x')\ndef test_a(): pass"), 1);
    assert.equal(py("@pytest.mark.xfail(\"sys.platform == 'win32'\", reason='flaky')\ndef test_a(): pass"), 0);
    assert.equal(py("@pytest.mark.xfail(True, reason='@bob until 2099-01-01: flaky')\ndef test_a(): pass"), 0);
    assert.equal(house("packages/hello/Tests/HelloTests.swift", '@Test(.disabled("flaky")) func a() {}\n@Test(.disabled(if: onCI)) func b() {}\n').skips, 1);
    assert.equal(house("packages/hello/src/lib.rs", '#[test]\n#[ignore]\nfn a() {}\n#[ignore = "@carol until 2099-01-01: needs network"]\nfn b() {}\n').skips, 1);
    assert.equal(house("packages/hello/android/src/test/java/HelloTest.kt", '@Ignore("flaky")\n@Test fun a() {}\n').skips, 1);
    const known = (failing) => house("apps/browser/scripts/sim/known.json", JSON.stringify({ failing, holding: [] }, null, 1)).skips;
    assert.equal(known([{ issue: 1, rule: "pins", steps: [] }]), 1);
    assert.equal(known([{ issue: 1, rule: "pins", owner: "@dana", expires: "2099-01-01", steps: [] }]), 0);
    assert.equal(known([{ issue: 1, rule: "pins", owner: "dana", expires: "2099-01-01", steps: [] }]), 1);
    assert.equal(known([null, 3]), 2);
    assert.equal(known([{ issue: 1, owner: ["@dana"], expires: "2099-01-01" }]), 1);
    assert.equal(house("apps/browser/scripts/sim/known.json", "null").skips, 0);
    assert.equal(house("apps/browser/scripts/sim/known.json", '{"failing":{}}').skips, 1);
  });
  test("a skip past its date warns and passes; .only and a date that isn't one fail", () => {
    const markers = [];
    const files = [
      ["apps/browser/src/state/hello/hello.test.mjs", 'test("a", { todo: "@alice until 2026-01-31: open" }, () => {});\ntest("b", { skip: "@bob until 2099-01-31: open" }, () => {});\n'],
      ["apps/browser/scripts/sim/known.json", JSON.stringify({ failing: [{ issue: 7, owner: "@dana", expires: "2026-02-01" }] })],
    ];
    findViolations(files, markers);
    const late = (today) => lapsed(markers, today).map(({ path, line, text }) => `${path}:${line} ${text}`);
    assert.deepEqual(late("2026-02-01"), ["apps/browser/src/state/hello/hello.test.mjs:1 todo for @alice expired 2026-01-31: fix it, or move the date with the owner's OK"]);
    assert.equal(late("2026-02-02").length, 2);
    assert.equal(late("2026-01-31").length, 0);
    assert.deepEqual(breaches(markers), [], "a passed date never fails");
    assert.equal(annotation(lapsed(markers, "2026-02-01")[0]), "::warning file=apps/browser/src/state/hello/hello.test.mjs,line=1::todo for @alice expired 2026-01-31: fix it, or move the date with the owner's OK");
    assert.match(expirySummary([], lapsed(markers, "2026-02-01")), /^## Expiring skips\n\nPast their date \(a warning, not a failure\):\n\n- `apps\/browser\/src\/state\/hello\/hello\.test\.mjs:1` todo for @alice/);
    const impossible = [];
    findViolations([["apps/browser/src/state/hello/hello.test.mjs", 'test("a", { skip: "@a until 2099-02-30: x" }, () => {});\n'], ["apps/browser/scripts/sim/known.json", '{"failing":[{"issue":1,"owner":"@d","expires":"soon"}]}']], impossible);
    assert.equal(breaches(impossible).length, 2);
    const scoped = [];
    findViolations([["apps/browser/src/state/hello/hello.test.mjs", 'describe("a", () => {\n  const reason = "@al until 2099-01-01: x";\n  test("a", { skip: reason }, fn);\n});\ndescribe("b", () => {\n  const reason = "@al until 2001-01-01: x";\n  test("b", { skip: reason }, fn);\n});\n']], scoped);
    assert.deepEqual(lapsed(scoped, "2026-01-01").map(({ line, text }) => `${line} ${text.split(":")[0]}`), ["7 skip for @al expired 2001-01-01"]);
    const focused = [];
    findViolations([["apps/browser/src/state/hello/hello.test.mjs", 'test.only("a", () => {});\n']], focused);
    assert.deepEqual(breaches(focused), ["  apps/browser/src/state/hello/hello.test.mjs:1 .only, which never belongs in a commit"]);
    const owners = [];
    findViolations([["apps/browser/scripts/sim/known.json", JSON.stringify({ failing: [{ issue: 1, expires: "2099-01-01" }, { issue: 2, owner: "@dana", expires: "" }, { issue: 3, owner: "@dana" }] })]], owners);
    assert.deepEqual(breaches(owners), ['  apps/browser/scripts/sim/known.json:1 quarantine until "", which isn\'t a date (YYYY-MM-DD) with an @owner']);
    assert.equal(house("apps/browser/scripts/sim/known.json", JSON.stringify({ failing: [{ issue: 1, expires: "2099-01-01" }] })).skips, 1);
    const twice = [];
    findViolations([["apps/browser/scripts/sim/known.json", '{"failing":[{"issue":7,"owner":"@dana","expires":"2026-01-01"},\n{"issue":7,"owner":"@dana","expires":"2026-01-02"}]}']], twice);
    assert.deepEqual(twice.map((marker) => marker.line), [1, 2]);
  });
  const scan = (() => {
    let result = null;
    return () => {
      if (!result) {
        const markers = [];
        result = { found: findViolations(workingTreeFiles(), markers), markers };
      }
      return result;
    };
  })();
  test("no .only and no date that isn't one; a skip past its date only warns", (t) => {
    const { markers } = scan();
    for (const warning of lapsed(markers, todayUtc())) {
      t.diagnostic(`warning: ${warning.path}:${warning.line} ${warning.text}`);
      console.log(annotation(warning));
    }
    const failing = breaches(markers);
    assert.equal(failing.length, 0, `.only, or an expiry that isn't a date (.agents/guides/conventions.md, expiring-skip):\n${failing.join("\n")}`);
  });
  const scratchRepos = () => {
    const base = mkdtempSync(posix.join(tmpdir(), "conventions-repo-"));
    const tool = posix.join(base, "tool");
    const repo = posix.join(base, "repo");
    cpSync(ROOT + "tools/checks/conventions", posix.join(tool, "tools/checks/conventions"), { recursive: true });
    const put = (root, path, text) => {
      mkdirSync(posix.dirname(posix.join(root, path)), { recursive: true });
      writeFileSync(posix.join(root, path), text);
    };
    put(tool, BASELINE_PATH, "{}\n");
    put(repo, BASELINE_PATH, `${JSON.stringify({ comments: { "apps/browser/src/state/hello/hello.ts": 1 } })}\n`);
    put(repo, "apps/browser/src/state/hello/hello.ts", "export const a = 1;\n// a known note\n");
    const gitIn = (dir, ...args) => {
      const result = spawnSync("git", ["-C", dir, "-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgSign=false", "-c", "maintenance.auto=false", "-c", "tag.gpgSign=false", ...args], { encoding: "utf8" });
      assert.equal(result.status, 0, `git ${args.join(" ")}: ${result.stderr}`);
    };
    gitIn(repo, "init", "-q");
    gitIn(repo, "add", "-A");
    gitIn(repo, "commit", "-q", "-m", "init");
    const run = (...args) => spawnSync(process.execPath, [posix.join(tool, CONVENTIONS_TEST), ...args], { encoding: "utf8" });
    return { base, tool, repo, run };
  };
  test("--repo reads the baseline and the manifest from that repository, for the working tree and for --from-head", () => {
    const { base, repo, run } = scratchRepos();
    try {
      for (const args of [["--report", "--repo", repo], ["--report", "--from-head", "--repo", repo]]) {
        const result = run(...args);
        assert.equal(result.status, 0, `${args.join(" ")}: ${result.stdout.slice(-400)}${result.stderr.slice(-400)}`);
        assert.match(result.stdout, /Matches the baseline\./);
      }
    } finally {
      rmSync(base, { recursive: true, force: true });
    }
  });
  test("a path after --only is a path, never a mode", () => {
    const { base, tool, repo, run } = scratchRepos();
    try {
      const head = spawnSync("git", ["-C", repo, "rev-parse", "HEAD"], { encoding: "utf8" }).stdout.trim();
      const toolBaseline = readFileSync(posix.join(tool, BASELINE_PATH), "utf8");
      for (const mode of ["--write-baseline", "--expired", "--show"]) {
        const result = run("--report", "--commit", head, "--repo", repo, "--only", mode, "apps/browser/src/state/hello/hello.ts");
        assert.equal(result.status, 0, `${mode}: ${result.stdout.slice(-400)}${result.stderr.slice(-400)}`);
        assert.match(result.stdout, /Matches the baseline\./, mode);
        assert.equal(readFileSync(posix.join(tool, BASELINE_PATH), "utf8"), toolBaseline, mode);
      }
    } finally {
      rmSync(base, { recursive: true, force: true });
    }
  });
  test("an option that takes a value refuses to run without one", () => {
    const { base, repo, run } = scratchRepos();
    try {
      for (const args of [["--report", "--commit", "--only", "x"], ["--report", "--commit"], ["--report", "--repo", "--from-head"], ["--report", "--commit", "HEAD", "--repo"]]) {
        const result = run(...args);
        assert.equal(result.status, 2, `${args.join(" ")}: ${result.stdout.slice(-300)}`);
        assert.match(result.stderr, /needs a value/, args.join(" "));
      }
      assert.equal(run("--report", "--commit", "HEAD", "--repo", repo).status, 0);
    } finally {
      rmSync(base, { recursive: true, force: true });
    }
  });
  test("a committed file whose name holds a tab is scanned under its whole name", () => {
    const { base, repo, run } = scratchRepos();
    try {
      const tabbed = "apps/browser/src/state/hello/a\tb.ts";
      writeFileSync(posix.join(repo, tabbed), "export const a = 1;\n// a stray note\n");
      const gitIn = (...args) => spawnSync("git", ["-C", repo, "-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgSign=false", "-c", "maintenance.auto=false", ...args], { encoding: "utf8" });
      assert.equal(gitIn("add", "-A").status, 0);
      assert.equal(gitIn("commit", "-q", "-m", "tabbed").status, 0);
      const result = run("--report", "--commit", "HEAD", "--repo", repo, "--only", tabbed);
      assert.equal(result.status, 1, result.stdout.slice(-400));
      assert.ok(result.stdout.includes(`new    ${tabbed}: 1`), result.stdout.slice(-400));
    } finally {
      rmSync(base, { recursive: true, force: true });
    }
  });
  test("fixture repositories commit even where the developer signs every commit", () => {
    const config = posix.join(mkdtempSync(posix.join(tmpdir(), "conventions-gitconfig-")), "config");
    writeFileSync(config, "[commit]\n\tgpgSign = true\n[tag]\n\tgpgSign = true\n[gpg]\n\tprogram = false\n");
    const before = process.env.GIT_CONFIG_GLOBAL;
    process.env.GIT_CONFIG_GLOBAL = config;
    let scratch;
    try {
      scratch = scratchRepos();
      assert.equal(spawnSync("git", ["-C", scratch.repo, "rev-parse", "--verify", "-q", "HEAD"]).status, 0);
    } finally {
      if (before === undefined) delete process.env.GIT_CONFIG_GLOBAL;
      else process.env.GIT_CONFIG_GLOBAL = before;
      if (scratch) rmSync(scratch.base, { recursive: true, force: true });
      rmSync(posix.dirname(config), { recursive: true, force: true });
    }
  });
  test("agent doc dead-path check catches missing repo paths and skips globs, placeholders and fences", () => {
    const sample = [
      "Real: `tools/checks/conventions/conventions.test.mjs`, `crates/app/src/cli/mod.rs:14`, `spec/config.md#top`.",
      "Skip: `apps/browser/scripts/*-test.mjs`, `scripts/foo?.mjs`, `scripts/[ab].mjs`, `scripts/<name>.sh`, `engine/chromium/.../ac.cc`, `packages/{core,sync}`, `scripts/.notary.env`.",
      "Dead: `apps/browser/src/deleted.ts` and `packages/shell`.",
      "```sh",
      "cat `apps/browser/src/inside-fence.ts`",
      "```",
      "````md",
      "```sh",
      "echo ok",
      "```",
      "Still inside four-backtick fence: `apps/browser/src/still-inside-fence.ts`",
      "```` trailing text does not close",
      "Also inside: `apps/browser/src/after-non-closing-fence.ts`",
      "````  ",
      "~~~md",
      "```",
      "Inside tilde fence: `apps/browser/src/inside-tilde-fence.ts`",
      "~~~",
      "```tools/checks/conventions/conventions.test.mjs```",
      "After closed fence and inline triple-backtick: `apps/browser/src/after-closed-fence.ts`",
    ].join("\n");
    assert.deepEqual(deadAgentDocPaths(REPO, [[".agents/guides/sample.md", sample]]), [
      ".agents/guides/sample.md:3 -> apps/browser/src/deleted.ts",
      ".agents/guides/sample.md:3 -> packages/shell",
      ".agents/guides/sample.md:20 -> apps/browser/src/after-closed-fence.ts",
    ]);
    const rootsSample = [
      "Real: `.agents/skills/release/SKILL.md`, `third_party/gpui/gpui/Cargo.toml`, `infra/shared.ts`, `integrations/raycast/src/scripts.test.ts`, `tools/brand`, `tools/lint-rules/pending.txt`.",
      "Ignored external/local: `.claude/settings.local.json`, `third_party/llvm-build/Release+Asserts`.",
      "Dead: `.claude/skills/missing/SKILL.md`, `third_party/gpui/missing.rs`, `infra/missing.yml`, `extras/missing`, `assets/missing.png`, `tools/missing.rs`.",
    ].join("\n");
    assert.deepEqual(deadAgentDocPaths(REPO, [[".agents/guides/roots.md", rootsSample]]), [
      ".agents/guides/roots.md:3 -> .claude/skills/missing/SKILL.md",
      ".agents/guides/roots.md:3 -> third_party/gpui/missing.rs",
      ".agents/guides/roots.md:3 -> infra/missing.yml",
      ".agents/guides/roots.md:3 -> extras/missing",
      ".agents/guides/roots.md:3 -> assets/missing.png",
      ".agents/guides/roots.md:3 -> tools/missing.rs",
    ]);
    assert.deepEqual(deadAgentDocPaths(REPO, [["apps/ios/AGENTS.md", "Run `scripts/asc.mjs` or `scripts/missing.mjs`."]]), [
      "apps/ios/AGENTS.md:1 -> scripts/missing.mjs",
    ]);
    const sparse = mkdtempSync(posix.join(tmpdir(), "conventions-sparse-"));
    try {
      const gitIn = (...args) => spawnSync("git", ["-C", sparse, "-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgSign=false", "-c", "maintenance.auto=false", ...args], { encoding: "utf8" });
      assert.equal(gitIn("init", "-q").status, 0);
      mkdirSync(posix.join(sparse, "apps/site/public/release-videos"), { recursive: true });
      writeFileSync(posix.join(sparse, "apps/site/public/release-videos/kept.mp4"), "x");
      writeFileSync(posix.join(sparse, "apps/site/public/release-videos/deleted.mp4"), "y");
      assert.equal(gitIn("add", "-A").status, 0);
      assert.equal(gitIn("commit", "-q", "-m", "init").status, 0);
      assert.equal(gitIn("update-index", "--skip-worktree", "apps/site/public/release-videos/kept.mp4").status, 0);
      rmSync(posix.join(sparse, "apps/site/public/release-videos/kept.mp4"));
      rmSync(posix.join(sparse, "apps/site/public/release-videos/deleted.mp4"));
      assert.deepEqual(
        deadAgentDocPaths(`${sparse}/`, [[".agents/guides/media.md", "Kept: `apps/site/public/release-videos/kept.mp4`, dir `apps/site/public/release-videos`. Deleted: `apps/site/public/release-videos/deleted.mp4`."]]),
        [".agents/guides/media.md:1 -> apps/site/public/release-videos/deleted.mp4"],
      );
    } finally {
      rmSync(sparse, { recursive: true, force: true });
    }
  });
  test("iPhone settings are written through LiveSettings, because UserDefaults hides them from the Rust settings (#14812)", () => {
    const allowed = new Set([
      "ArdiaRuntime/Sources/ArdiaRuntime/CustomFilterLists.swift",
      "ArdiaRuntime/Sources/ArdiaRuntime/DefaultBrowserStatus.swift",
      "ArdiaRuntime/Sources/ArdiaRuntime/LiveSettings.swift",
      "ArdiaRuntime/Sources/ArdiaRuntime/NightShade.swift",
      "ArdiaRuntime/Sources/ArdiaRuntime/SettingsBridge.swift",
      "ArdiaRuntime/Sources/ArdiaRuntime/TranslationPreferences.swift",
      "ArdiaUI/Sources/ArdiaBrowsing/Reader/ReaderView.swift",
      "ArdiaUI/Sources/ArdiaIntegration/Focus/SpaceFocus.swift",
      "ArdiaUI/Sources/ArdiaPageMenu/Model/PageMenuTile.swift",
      "ArdiaUI/Sources/ArdiaShell/Core/SiteStore.swift",
      "ArdiaUI/Sources/ArdiaShell/Links/AirTrafficStore.swift",
      "ArdiaUI/Sources/ArdiaSystem/Notifications/NotificationPreferences.swift",
      "ArdiaUI/Sources/ArdiaSystem/Share/ShareRecentsStore.swift",
      "ArdiaUI/Sources/ArdiaSystem/Spotlight/SpotlightFingerprints.swift",
    ].map((path) => `apps/ios/${path}`));
    const ownArguments = (code, start) => {
      let own = "";
      for (let at = start, depth = 1; at < code.length && depth; at++) {
        if (code[at] === ")") depth--;
        if (depth === 1) own += code[at];
        if (code[at] === "(") depth++;
      }
      return own;
    };
    const writes = (text) => {
      const { code } = scanFile(text, "swift");
      let calls = code;
      for (let before = ""; before !== calls; ) [before, calls] = [calls, calls.replace(/\((?:[^()]|\(\))+\)/g, "()")];
      return /@AppStorage\b|[dD]efaults\b(?:\(\))?(?:\s*[?!]?\.\w+(?:\(\))?)*?\s*[?!]?\.setValue\(/.test(calls) || [...code.matchAll(/\.set\(/g)].some((call) => /\bforKey:/.test(ownArguments(code, call.index + call[0].length)));
    };
    for (const text of [
      "UserDefaults.standard.set(isOn, forKey: Self.onKey)",
      "defaults.set(\n  Double(max(a, 1)),\n  forKey: key)",
      "UserDefaults.standard.setValue(true, forKey: key)",
      "UserDefaults.standard\n  .setValue(true, forKey: key)",
      "UserDefaults(suiteName: suite)?.setValue(true, forKey: key)",
      "UserDefaults(suiteName: name(of: makeSuite()))?.setValue(true, forKey: key)",
      "store.set(transform(clamp(value())), forKey: key)",
      '@AppStorage("reader.step") private var step = 1',
    ]) assert.ok(writes(text), text);
    for (const text of [
      "offset.set(0)\nlet on = defaults.bool(forKey: key)",
      "settings.set(key: .talkToMe, value: .bool(true))",
      "defaults.removeObject(forKey: key)",
      'setValue(1, forKey: "viewScale")',
      "offset.set(defaults.double(forKey: key))",
      "let on = defaults.bool(forKey: key)\nview.setValue(on, forKey: name)",
      "// Use LiveSettings instead of @AppStorage.\nstruct Empty {}",
      'let tip = "UserDefaults.standard.set(true, forKey: key)"',
    ]) assert.ok(!writes(text), text);
    const files = spawnSync("git", ["-C", REPO, "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "apps/ios/*.swift"], { encoding: "utf8" }).stdout.split("\0").filter((path) => path && !path.includes("/Tests/") && existsSync(REPO + path));
    assert.ok(files.length > 100);
    assert.deepEqual(files.filter((path) => !allowed.has(path) && writes(readFileSync(REPO + path, "utf8"))), [], "add the setting to SettingsKey and keep it in LiveSettings");
  });
  test("the iPhone changes its sync pairing through updatePairing, because a copy read before an await undoes a rename (#15627)", () => {
    const writers = (text) => {
      const { code } = scanFile(text, "swift");
      const functions = [...code.matchAll(/\bfunc (\w+)/g)];
      return [...code.matchAll(/\bpairingStore\s*\.\s*save\s*\(|(?<!\b(?:let|var)\s+)\bpairing\s*=(?!=)/g)].map(({ index }) => functions.findLast((match) => match.index < index)?.[1]);
    };
    assert.deepEqual(writers("func rename() {\n  try? pairingStore.save(updated)\n  self.pairing = updated\n}\nfunc move() { pairing=updated }\nfunc keep() {\n  pairingStore\n    .save(updated)\n}"), ["rename", "rename", "move", "keep"]);
    assert.deepEqual(writers("func read() {\n  let pairing = load()\n  guard var pairing = self.pairing, self.pairing == pairing else { return }\n  updatePairing(of: id) { $0.deviceName = name }\n}"), []);
    const allowed = ["performStart", "stamped", "adoptExpo", "updatePairing", "updatePairing", "connect", "connect", "stop"];
    assert.deepEqual(writers(readFileSync(REPO + "apps/ios/ArdiaRuntime/Sources/ArdiaRuntime/SyncCoordinator.swift", "utf8")), allowed, "change the current pairing with updatePairing");
  });
  test("the flags spec/cli.md says the Linux ardia launcher hands to the CLI are the ones it hands over", () => {
    const spec = readFileSync(REPO + "spec/cli.md", "utf8").replace(/\s+/g, " ");
    const sentence = spec.match(/The command answers its own flags (.*?), alone or after shared options/);
    assert.ok(sentence, "spec/cli.md names the flags the CLI answers on Linux");
    const documented = [...sentence[1].matchAll(/`ardia (-[^`]+)`/g)].map((match) => match[1]).sort();
    const launcher = readFileSync(REPO + "scripts/build/linux/ardia-launch", "utf8");
    const arm = launcher.match(/^\s*((?:-[-a-z]+ \| )*-[-a-z]+)\) return 0 ;;$/m);
    assert.ok(arm, "scripts/build/linux/ardia-launch has one case arm that hands flags to the CLI");
    const handed = arm[1].split(" | ").filter((flag) => flag !== "--skill").sort();
    assert.deepEqual(handed, documented);
  });
  test("every service image starts from the same pinned Node, so a security update can't miss one", () => {
    const files = spawnSync("git", ["-C", REPO, "ls-files", "-z", "--", "*Dockerfile"], { encoding: "utf8" }).stdout.split("\0").filter(Boolean);
    const nodes = files.flatMap((path) => [...readFileSync(REPO + path, "utf8").matchAll(/^FROM\s+(?:--\S+\s+)?(\S*\bnode:\S+)/gim)].map((match) => ({ path, image: match[1] })));
    assert.ok(nodes.length > 5);
    const [first] = nodes;
    assert.deepEqual(nodes.filter(({ image }) => image !== first.image).map(({ path, image }) => `${path}: ${image}, not ${first.image}`), []);
  });
  test("an iPhone tab's features read the address of the page on screen, not of a load WebKit dropped (#15725)", () => {
    const reads = (text) => /\b(?:webView|view|web)[?!]?\.url\b/.test(text);
    for (const text of ["LoginOrigin(url: webView?.url)", "let view = webView\nlet page = view.url", "web!.url?.host()"]) assert.ok(reads(text), text);
    assert.ok(!reads("LoginOrigin(url: self.pageURL)"));
    const files = git(["ls-files", "-z", "--", "apps/ios/ArdiaUI/Sources/ArdiaWeb", "apps/ios/ArdiaRuntime/Sources"]).toString().split("\0")
      .filter((path) => /\/WebTab\+\w+\.swift$|\/ArdiaRuntime\/Sources\/.*\.swift$/.test(path));
    assert.ok(files.length > 40);
    assert.deepEqual(files.filter((path) => reads(readFileSync(REPO + path, "utf8"))), [], "read WebTab.pageURL");
  });
  test("the iPhone app moves a page through history only once a stopped Back or Forward is undone (#15800)", () => {
    const direct = /\b(?:webView|view)[?!]?\.(?:goBack|goForward|go|reload|load)\([^)\n]*/g;
    const firstLoads = ["view.load(URLRequest(url: pendingURL", "view.load(URLRequest(url: pendingURL", "webView.load(URLRequest(url: url"];
    const repair = ["webView.go(to: unreached"];
    const crashRecovery = ["view.reload(", "view.load(URLRequest(url: url"];
    const paths = git(["ls-files", "-z", "--", "apps/ios/ArdiaUI/Sources/*.swift"]).toString().split("\0").filter(Boolean);
    assert.ok(paths.some((path) => path.endsWith("/WebTab.swift")));
    const found = paths.flatMap((path) => (readFileSync(REPO + path, "utf8").match(direct) ?? []).map((call) => `${posix.basename(path)} ${call}`));
    assert.deepEqual(found, [...firstLoads, ...repair, ...crashRecovery].map((call) => `WebTab.swift ${call}`), "move the page inside WebTab.afterHistoryRepair");
  });
  test("the phone apps copy, share and drag a page's address only through the link cleaner (#13385, #15221)", () => {
    const sinks = /asteboard(?:\.general)?\.(?:urls?|strings?|items) = |\.(?:setItems|addItems|setObjects|setItemProviders)\(|forPasteboardType:|\bUIActivityViewController\(|\bShareLink\(|\bShareActivityView\(|\bTextShare\.present\(|\.sharedText\(title: |\bshare\(text: S|\.setPrimaryClip\(|\bClipData\.new\w+\(|\bputExtra\(Intent\.EXTRA_(?:TEXT|STREAM),|\b(?:copy|share)Text\(context,|\bLocalClipboard|\bactions\.cleanLink = |\bcleanLink: \{|\.draggableLink\(|\bdraggable\(|\bNSItemProvider\(object:|\bregisterObject\((?!.*\.ownProcess\b)|\bUIAction\(title: String\(localized: "Share"\)/;
    const roots = ["apps/ios/App", "apps/ios/Extensions", "apps/ios/ArdiaUI/Sources", "apps/ios/ArdiaRuntime/Sources", "apps/android/app/src/main"];
    const paths = git(["ls-files", "-z", "--", ...roots]).toString().split("\0").filter((path) => /\.(?:swift|kt)$/.test(path));
    assert.ok(paths.length > 300);
    const sinkOf = (path, line) => {
      const [sink] = line.match(sinks) ?? [];
      const composeGesture = sink === "draggable(" && path.endsWith(".kt");
      return sink && !composeGesture && `${posix.basename(path)} ${sink.trim()}${/clean(?:Link|ShareItems)\(|\.sharedText\(title: [\w.]*\bcleanLinkTitle\(/.test(line) ? " cleaned" : ""}`;
    };
    const sinksIn = (path, text) => text.split("\n").map((line) => sinkOf(path, line)).filter(Boolean);
    const found = paths.flatMap((path) => sinksIn(path, readFileSync(REPO + path, "utf8")));
    const allowed = [
      "AppUpdates.kt .setPrimaryClip(",
      "BrowseForMeScreen.kt copyText(context,",
      "BrowseForMeScreen.kt shareText(context,",
      "DeckCardInteractions.swift NSItemProvider(object: cleaned",
      "DeckCardInteractions.swift UIActivityViewController(",
      'DeckCardMenu.swift UIAction(title: String(localized: "Share") cleaned',
      "DeckGridTile.swift registerObject( cleaned",
      "DeckRoot.swift actions.cleanLink = cleaned",
      "DownloadsList.swift .draggableLink(",
      "DownloadsList.swift ShareLink(",
      "DraggableLink.swift draggable( cleaned",
      "DuoBrowsing.swift TextShare.present( cleaned",
      "FileUploads.kt ClipData.newRawUri(",
      "LinkPasteboard.swift .setItems(",
      "LinkPasteboard.swift asteboard.url =",
      "LinkRow.swift .draggableLink( cleaned",
      "LinkRow.swift ShareLink( cleaned",
      "LinkRow.swift draggable( cleaned",
      "LiveServices.swift UIActivityViewController(",
      "LiveServices.swift share(text: S",
      "LiveServices.swift share(text: S",
      "PageMenu.kt .setPrimaryClip(",
      "PageMenu.kt ClipData.newPlainText( cleaned",
      "PageMenu.kt putExtra(Intent.EXTRA_TEXT, cleaned",
      "PageMenuRoot.swift ShareActivityView( cleaned",
      "PageOverlayLayers.swift TextShare.present( cleaned",
      "ResearchView.swift asteboard.general.string =",
      "SearchPinsRow.swift .draggableLink( cleaned",
      "SearchStage.swift asteboard.general.string =",
      "SearchStage.swift cleanLink: { cleaned",
      "SettingsPanes.kt putExtra(Intent.EXTRA_TEXT,",
      "ShareActivityView.swift UIActivityViewController(",
      "SummaryCard.kt .setPrimaryClip(",
      "SummaryCard.kt copyText(context,",
      "SummaryCard.kt putExtra(Intent.EXTRA_TEXT,",
      "SummaryCard.kt shareText(context,",
      "TextShare.swift UIActivityViewController(",
      'WebTab.swift UIAction(title: String(localized: "Share")',
    ];
    const unlisted = (writes) => {
      const left = [...allowed];
      return writes.filter((sink) => {
        const at = left.indexOf(sink);
        if (at >= 0) left.splice(at, 1);
        return at < 0;
      }).sort();
    };
    const again = sinksIn("LinkPasteboard.swift", "      pasteboard.url = rawURL");
    assert.deepEqual(unlisted([...allowed, ...again]), again, "a second write of a listed kind needs its own line");
    assert.deepEqual(unlisted(allowed.slice(1)), []);
    assert.ok(found.includes("DeckRoot.swift actions.cleanLink = cleaned"), "DeckCardActions.cleanLink returns the address unchanged until DeckRoot sets it");
    assert.deepEqual(unlisted(found), [], "Copy, share and drag page links with LinkPasteboard and core.cleanLink on iPhone, copyLink and shareLink on Android. List a write here only if it can't carry a page's address, or cleans it");
  });
  test("an Android sync cycle never saves the pairing it read, because a rename or folder change can land while it saves (#15466)", () => {
    const source = readFileSync(REPO + "apps/android/app/src/main/kotlin/com/ardia/android/sync/AndroidSync.kt", "utf8");
    const [cycle] = source.match(/^ {4}private suspend fun runCycle\([\s\S]*?^ {4}\}$/m) ?? [];
    assert.ok(cycle, "runCycle moved: point this check at the code that marks the chain seen");
    assert.doesNotMatch(cycle, /\bpairingStore\s*\.\s*save\(/, "Change the stored pairing with a SyncPairingStore function that reads it again first, such as markChainSeen");
    assert.match(cycle, /stateFlow\.update\s*\{\s*it\.withChainSeen\(/, "Check the current pairing inside the state update after the save");
  });
  test("Android code saves a core with shutdown(), because close() returns before the last changes are written", () => {
    const files = spawnSync("git", ["-C", REPO, "ls-files", "-z", "--", "apps/android/*.kt"], { encoding: "utf8" }).stdout.split("\0").filter(Boolean);
    const users = files.map((path) => ({ path, text: readFileSync(REPO + path, "utf8") })).filter(({ text }) => /^import com\.ardia\.mobile\.Core$/m.test(text));
    assert.ok(users.length > 5);
    const unsaved = (text) => {
      const opened = [...text.matchAll(/\bval (\w+)(?:: Core)? = (?:try \{\s*)?(?:Core\.\w+|core)\(/g)];
      return [...text.matchAll(/\b(\w+)\??\.close\(\)/g)].flatMap(({ 1: name, index }) => {
        const core = opened.findLast((match) => match[1] === name && match.index < index);
        return core && !new RegExp(`\\b${name}\\??\\.shutdown\\(\\)`).test(text.slice(core.index, index)) ? [name] : [];
      });
    };
    const saved = "val core = core()\ncore.shutdown()\ncore.close()\n";
    assert.deepEqual(unsaved(saved), []);
    assert.deepEqual(unsaved(`${saved}val core = core()\ncore.close()\n`), ["core"], "another core's shutdown() doesn't count");
    assert.deepEqual(users.flatMap(({ path, text }) => unsaved(text).map((name) => `${path}: call ${name}.shutdown() before ${name}.close()`)), []);
  });
  test("Android buttons that forget the recovery phrase are off while sync connects, because pairing still reads it (#15333)", () => {
    const files = git(["ls-files", "-z", "--", "apps/android/app/src/main/*.kt"]).toString().split("\0").filter(Boolean);
    const calls = files.flatMap((path) => [...readFileSync(REPO + path, "utf8").matchAll(/(enabled = !state\.connecting,\s*onClick = \{\s*)?\b\w+(?:\??\.|::)forgetPhrase\b/g)].map(([, gate]) => ({ path, gate })));
    assert.ok(calls.length > 0);
    assert.deepEqual(calls.filter(({ gate }) => !gate).map(({ path }) => `${path}: put enabled = !state.connecting, right before the onClick that calls forgetPhrase`), []);
  });
  test("Android settings are written through CoreStore, because SharedPreferences hides them from the Rust settings (#14446)", () => {
    const main = "apps/android/app/src/main/kotlin/com/ardia/android/";
    const allowed = [
      "AppIcons.kt",
      "browse/AirTrafficStore.kt",
      "core/ExpoUpgrade.kt",
      "filtering/CoreBlockingStore.kt",
      "reading/ReadingChoices.kt",
      "sync/PendingSends.kt",
      "telemetry/TelemetryStore.kt",
      "ui/PageMenuActions.kt",
      "ui/StartCustomization.kt",
      "update/AppUpdates.kt",
    ].map((path) => main + path);
    const writes = (text) => /\bedit\s*(?:\{|\((?:\s*commit\s*=\s*\w+\s*)?\)(?!(?:\s*\.(?:remove\([^()]*\)|clear\(\)))+\s*\.(?:apply|commit)\(\)))/.test(text);
    for (const text of [
      "prefs.edit().apply { if (value is Boolean) putBoolean(key, value) else putString(key, value.toString()) }.apply()",
      "prefs.edit()\n    .putInt(KEY, 1)\n    .apply()",
      "prefs()?.edit()?.putString(key, value)?.commit()",
      "val editor = prefs.edit()\neditor.putLong(KEY, 1L)",
      "prefs.edit().remove(OLD).putFloat(KEY, 1f).apply()",
      "prefs.edit { putStringSet(KEY, names) }",
      "prefs.edit(commit = true) { putString(KEY, name) }",
    ]) assert.ok(writes(text), text);
    for (const text of [
      "Bundle().apply { putString(KEY, name) }",
      "bundle.putBoolean(KEY, true)",
      "intent.putExtra(KEY, name)",
      "preferences.edit().remove(name).apply()",
      "address.edit(next)",
    ]) assert.ok(!writes(text), text);
    const files = spawnSync("git", ["-C", REPO, "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "apps/android/app/src/main/*.kt"], { encoding: "utf8" }).stdout.split("\0").filter((path) => path && existsSync(REPO + path));
    assert.deepEqual(files.filter((path) => writes(readFileSync(REPO + path, "utf8"))).sort(), allowed, "keep a setting in CoreStore; a listed file that stops writing leaves the list");
  });
  test("every load WebTab starts goes through requested(_:), so a Stop pressed before it starts can be held", () => {
    const unheld = (text) => count(scanFile(text, "swift").code, /(?<!requested\(\s*)(?:\b(?:view|webView)|\$0)[?!]?\s*\.\s*(?:load\w*|reload\w*|goBack|goForward|go)\s*\(/g);
    assert.equal(unheld("view.load(request)\nwebView?.reload()\nwebView!.goBack()\nview\n  .go(to: item)\nwebView.loadHTMLString(html, baseURL: nil)\nafterHistoryRepair { $0.reload() }"), 6);
    assert.equal(unheld("requested(view.load(request))\nrequested(webView?.goBack())\nself?.requested($0.reload())\ntab.reload()\nwebView.stopLoading()"), 0);
    const files = git(["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "apps/ios/ArdiaUI/Sources/ArdiaWeb/Host/WebTab*.swift"]).toString().split("\0").filter((path) => path && existsSync(REPO + path));
    assert.ok(files.length > 3);
    assert.deepEqual(files.filter((path) => unheld(readFileSync(REPO + path, "utf8").replace("webView.go(to: unreached)", ""))), [], "wrap the load in requested(_:); only the history repair, which is refused, skips it");
  });
  test("every Android text field a person can reach in Incognito tells the keyboard not to learn (#14184)", () => {
    const fields = /(?<![\w.])(?:Basic|Outlined|Decorated)?TextField\s*\(/g;
    const bare = (text) => {
      const { code } = scanFile(text, "kotlin");
      const covered = [];
      for (const { index } of code.matchAll(/(?<!fun )\bNoPersonalizedLearning\s*\([^)]*\)\s*\{/g)) {
        let at = code.indexOf("{", index);
        const start = at;
        for (let depth = 0; at < code.length; at++) {
          if (code[at] === "{") depth++;
          if (code[at] === "}" && !--depth) break;
        }
        covered.push([start, at]);
      }
      return [...code.matchAll(fields)].filter(({ index }) => !covered.some(([start, end]) => index > start && index < end)).length;
    };
    assert.equal(bare("BasicTextField(a)\nOutlinedTextField (b)\nNoPersonalizedLearning(on) { Box { BasicTextField(c) } }\nTextField(d)"), 3);
    assert.equal(bare("NoPersonalizedLearning(on) { OutlinedTextField(a) }\nval x: TextFieldValue = y"), 0);
    const settings = ["AirTrafficPane", "CustomSiteSearchesPane", "FilterListSettings", "SettingsHome"];
    const wrappedByCaller = ["AddressField"];
    const allowed = ["sync/SyncSettings", ...[...settings, ...wrappedByCaller].map((name) => `ui/${name}`)].map((name) => `apps/android/app/src/main/kotlin/com/ardia/android/${name}.kt`);
    const files = git(["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "apps/android/app/src/main/*.kt"]).toString().split("\0").filter((path) => path && existsSync(REPO + path));
    assert.ok(files.length > 50);
    assert.deepEqual(files.filter((path) => bare(readFileSync(REPO + path, "utf8"))).sort(), allowed.sort(), "wrap the field in NoPersonalizedLearning(incognito); a listed file that no longer needs it leaves the list");
  });
  test("Swift tests open their UserDefaults with ScratchDefaults, because a named suite leaves a plist in ~/Library/Preferences", () => {
    const named = (text) => count(scanFile(text, "swift").code, /(?:\bUserDefaults|\.\s*init)\s*\(\s*suiteName\s*:/g);
    assert.equal(named('let a = UserDefaults(suiteName: name)\nlet b = UserDefaults\n  .init(\n    suiteName : "b")\nlet c = names.map(UserDefaults.init(suiteName:))\nlet d: UserDefaults? = .init(suiteName: name)\n'), 4);
    assert.equal(named('let a = ScratchDefaults()\nlet b = UserDefaults.standard\nlet c = ShareRecentsStore(suiteName: name)\nlet d = "UserDefaults(suiteName: name)"\n'), 0);
    const helper = "apps/ios/ArdiaUI/Tests/ArdiaTestSupport/ScratchDefaults.swift";
    const inTests = (path) => /^(?:apps|packages)\/(?:.+\/)?[Tt]ests\/.+\.swift$/.test(path) && path !== helper;
    assert.ok(inTests("packages/hello/Tests/HelloTests/HelloTests.swift"));
    assert.ok(inTests("packages/hello/tests/HelloTests.swift"));
    assert.ok(!inTests("apps/hello/Sources/Hello/HelloStore.swift"));
    const files = git(["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "apps/*.swift", "packages/*.swift"]).toString().split("\0").filter((path) => inTests(path) && existsSync(REPO + path));
    assert.ok(files.length > 5);
    assert.deepEqual(files.filter((path) => named(readFileSync(REPO + path, "utf8"))).map((path) => `${path}: use ScratchDefaults from ArdiaTestSupport`), []);
  });
  test("the phone apps take sync health from the sync call's own result, because its events arrive late (#15490)", () => {
    const listens = (text) => /(?:\.sync|\bCoreEvent\.Sync)(?:StatusChanged|NeedsAttention)\b/.test(text);
    for (const text of ["case .syncStatusChanged(let status, _, let pending):", "case .syncNeedsAttention(.chainMissing): break", "is CoreEvent.SyncStatusChanged -> Unit"]) assert.ok(listens(text), text);
    for (const text of ["case .syncViewChanged: nil", "let attention: SyncAttention", "is CoreEvent.TabsChanged -> Unit"]) assert.ok(!listens(text), text);
    const files = git(["ls-files", "-z", "--", "apps/ios/*/Sources/*.swift", "apps/ios/App/*.swift", "apps/android/app/src/main/*.kt"]).toString().split("\0").filter((path) => path && existsSync(REPO + path));
    assert.ok(files.some((path) => path.endsWith("/SyncCoordinator.swift")) && files.some((path) => path.endsWith("/AndroidSync.kt")));
    assert.deepEqual(files.filter((path) => listens(readFileSync(REPO + path, "utf8"))), ["apps/ios/ArdiaRuntime/Sources/ArdiaRuntime/CoreMapping.swift"], "set sync health in runCycle, from what cycle() returned");
  });
  test("AGENTS.md stays small, because every agent session loads all of it", () => {
    const bytes = readFileSync(REPO + "AGENTS.md").length;
    assert.ok(bytes <= 12_500, `AGENTS.md is ${bytes} bytes and may have 12500. Keep only rules that apply to every change, and move detail to the guide for its area (.agents/guides/)`);
  });
  test("agent docs reference existing repository paths", () => {
    const dead = deadAgentDocPaths(REPO, agentDocFiles());
    assert.deepEqual(dead, [], `Dead repository paths in AGENTS.md / .agents/guides/*.md:\n${dead.join("\n")}`);
  });
  test("something names every script, so a script nothing runs or documents is deleted or written down", () => {
    const sample = {
      "scripts/called.sh": "",
      "scripts/imported_helper.py": "",
      "scripts/runner.py": "from imported_helper import go\n",
      "scripts/documented.mjs": "",
      "scripts/orphan.mjs": "usage: node scripts/orphan.mjs\n",
      "scripts/orphan.test.sh": "",
      "scripts/build/linux/test_runner.py": "import runner\n",
      "tools/checks/invariants/one.mjs": "",
      ".github/workflows/a.yml": "run: scripts/called.sh\n",
      "spec/a.md": "`scripts/documented.mjs`, and not-orphan.mjs or orphan.mjs-old\n",
    };
    const unusedIn = (files) => unusedScripts(Object.keys(files), (path) => files[path]);
    assert.deepEqual(unusedIn(sample), ["scripts/orphan.mjs"]);
    assert.deepEqual(unusedIn({ ...sample, "README.md": "Run `scripts/orphan.mjs`." }), []);
    assert.deepEqual(unusedIn({ ...sample, "spec/a.md": "" }), ["scripts/documented.mjs", "scripts/orphan.mjs"]);
    const twins = { "scripts/a/tool.sh": "usage: tool.sh, or scripts/a/tool.sh\n", "scripts/b/tool.sh": "" };
    const twinsWith = (path, text) => unusedIn({ ...twins, [path]: text });
    assert.deepEqual(twinsWith("README.md", "Run `scripts/a/tool.sh`."), ["scripts/b/tool.sh"], "a path names one of two scripts that share a file name");
    assert.deepEqual(twinsWith("README.md", "Run a/tool.sh, not other/tool.sh."), ["scripts/b/tool.sh"]);
    assert.deepEqual(twinsWith("scripts/b/run.test.sh", "./tool.sh; tool.sh"), ["scripts/a/tool.sh"], "a script's neighbour comes first");
    assert.deepEqual(twinsWith("scripts/c/run.test.sh", '"$here/../b/tool.sh"'), ["scripts/a/tool.sh"]);
    assert.deepEqual(twinsWith("scripts/c/run.test.sh", '"$root/scripts/a/tool.sh"'), ["scripts/b/tool.sh"]);
    assert.deepEqual(twinsWith("scripts/c/run.test.sh", '"$here/tool.sh"'), [], "a folder known only at run time could be either");
    const files = [...new Set(git(["ls-files", "-z"]).toString().split("\0"))].filter((path) => path && existsSync(REPO + path) && lstatSync(REPO + path).isFile());
    assert.deepEqual(unusedScripts(files, (path) => readFileSync(REPO + path, "utf8")), [], "nothing in the repository names these: delete them, or say in a guide or README when to run them");
  });
  test("job logs are fetched with --allow-escape-sequences, because gh api prints nothing for a log with colours (#18988)", () => {
    const silent = (line) => /actions\/jobs\/[^\s"'`]*\/logs\b/.test(line) && !line.includes("--allow-escape-sequences");
    assert.ok(silent("gh api repos/o/r/actions/jobs/$id/logs 2>/dev/null"));
    assert.ok(!silent("gh api --allow-escape-sequences repos/o/r/actions/jobs/$id/logs"));
    const kept = /(?:\.test|-fixtures)\.mjs$/;
    const paths = git(["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "scripts", ".github", ".agents", "tools", "spec", "AGENTS.md"]).toString().split("\0");
    const files = [...new Set(paths)].filter((path) => path && !kept.test(path) && existsSync(REPO + path) && lstatSync(REPO + path).isFile());
    const found = files.flatMap((path) => readFileSync(REPO + path, "utf8").split("\n").flatMap((line, at) => (silent(line) ? [`${path}:${at + 1}`] : [])));
    assert.deepEqual(found, [], "read a job log with scripts/dev/agent/ci-status --job-log <job>");
  });
  test("NOTICE names existing repository paths, a wrapped one included", () => {
    const asDoc = (text) => ["NOTICE", text.replaceAll("`", "").replace(/\/\n\s+(\S+)/g, "/$1\n").replace(/^.+$/gm, "`$&`")];
    assert.deepEqual(deadAgentDocPaths(REPO, [asDoc("- Kept (MIT, see third_party/licenses/bangs.LICENSE), and gone: apps/gone/\n  notices.json, https://example.com/apps/x")]), ["NOTICE:1 -> apps/gone/notices.json"]);
    assert.deepEqual(deadAgentDocPaths(REPO, [asDoc(readFileSync(REPO + "NOTICE", "utf8"))]), [], "Point NOTICE at where each file moved, and restore any licence text that went with it");
  });
  test("an iPhone tab stops a page that hasn't shown before it steps Back or Forward (#15876)", () => {
    const bare = (text) => count(scanFile(text, "swift").code, /(?<!stopUnshownPage\(ifCanStep: \$0\.canGoBack\)\s*(?:self\?\.requested\(\s*)?)\$0\s*\.\s*goBack\s*\(|(?<!stopUnshownPage\(ifCanStep: \$0\.canGoForward\)\s*(?:self\?\.requested\(\s*)?)\$0\s*\.\s*goForward\s*\(/g);
    assert.equal(bare("afterHistoryRepair { $0.goBack() }\nself?.stopUnshownPage(ifCanStep: $0.canGoForward)\n$0.goBack()\n$0\n  .goForward()"), 3);
    assert.equal(bare("self?.stopUnshownPage(ifCanStep: $0.canGoBack)\n$0.goBack()\nself?.stopUnshownPage(ifCanStep: $0.canGoForward)\nself?.requested($0.goForward())\ntab.goBack()"), 0);
    assert.equal(bare("afterHistoryRepair { [weak self] in self?.requested($0.goBack()) }"), 1);
    const files = git(["ls-files", "-z", "--", "apps/ios/ArdiaUI/Sources", "apps/ios/ArdiaRuntime/Sources"]).toString().split("\0").filter((path) => path.endsWith(".swift"));
    assert.ok(files.length > 100);
    assert.deepEqual(files.filter((path) => bare(readFileSync(REPO + path, "utf8"))), [], "call stopUnshownPage(ifCanStep:) first, as WebTab.goBack() does");
  });
  test("iPhone test suites that serve pages share a few turns, and clearing website data runs alone (#17283)", () => {
    const clears = /\b(?:forgetStoredBrowsing|removeData)\b/, serves = /\b(?:\w*Server\(\)|NWListener|loadHTMLString|loadSimulatedRequest)/;
    const unmarked = (text) => scanFile(text, "swift").code.split(/^(?=@Suite\b)/m).filter((suite) => {
      const marks = suite.split(/\b(?:struct|class|actor|enum)\b/, 1)[0];
      return marks.startsWith("@Suite") && (clears.test(suite) ? !marks.includes(".clearsWebsiteData") : serves.test(suite) && !marks.includes(".loadsPages"));
    }).length;
    assert.equal(unmarked('@Suite("a", .loadsPages)\nstruct A { let s = SiteServer() }\n@Suite("b")\nstruct B { let c = 1 }\n@Suite("c", .clearsWebsiteData)\nstruct C { func d() { forgetStoredBrowsing() } }'), 0);
    assert.equal(unmarked('final class FileServer { let l: NWListener }\n@Suite("a")\nstruct A { let s = FileServer() }\n@Suite("b", .loadsPages)\nstruct B { func d() { forgetStoredBrowsing() } }'), 2);
    assert.equal(unmarked('@Suite(\n  "a struct of pages",\n  .loadsPages\n)\nstruct A { let s = SiteServer() }\n@Suite(\n  .clearsWebsiteData\n)\n@MainActor\nstruct B { func d() { forgetStoredBrowsing() } }'), 0);
    assert.equal(unmarked('@Suite(\n  "a"\n)\nstruct A { let s = SiteServer(), t = x.loadsPages }\n@Suite(\n  .loadsPages\n)\nstruct B { func d() { forgetStoredBrowsing() } }'), 2);
    const files = git(["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "apps/ios/ArdiaRuntime/Tests"]).toString().split("\0").filter((path) => path.endsWith("Tests.swift") && existsSync(REPO + path));
    assert.ok(files.length > 20);
    assert.deepEqual(files.filter((path) => unmarked(readFileSync(REPO + path, "utf8"))), [], "add .loadsPages or .clearsWebsiteData to the suite: clearing website data hangs a Back in another suite, and many page suites at once run into their time limits");
  });
  test("the iPhone's Talk to Me notices are for the PhononCore release every iPhone package pins", () => {
    const { revision, version } = JSON.parse(readFileSync(REPO + "apps/ios/ArdiaUI/Sources/ArdiaSettings/Resources/PhononCrateNotices.json", "utf8"));
    const resolved = git(["ls-files", "-z", "--", "apps/ios/**/Package.resolved"]).toString().split("\0").filter(Boolean);
    const pins = resolved.map((path) => {
      const state = JSON.parse(readFileSync(REPO + path, "utf8")).pins.find(({ identity }) => identity === "xn-ptts")?.state;
      return `${path}: ${state?.version} ${state?.revision}`;
    });
    const exact = /xn-ptts\.git", exact: "([^"]+)"/.exec(readFileSync(REPO + "apps/ios/ArdiaUI/Package.swift", "utf8"))?.[1];
    assert.ok(resolved.includes("apps/ios/ArdiaUI/Package.resolved"));
    assert.deepEqual([`apps/ios/ArdiaUI/Package.swift: ${exact} ${revision}`, ...pins].filter((pin) => !pin.endsWith(`: ${version} ${revision}`)), [], `The notices are for ${version} ${revision}: run scripts/mobile/phonon/phonon-notices-ios`);
  });
  test("editing or adding CLI sources applies the local rules to the entire changed file", () => {
    const path = "plugins/cli/ts/tests/example.test.ts";
    const src = "await sleep(20);";
    const blobs = new Map([[path, createHash("sha1").update(`blob ${src.length}\0${src}`).digest("hex")]]);
    assert.ok(matchesImport(blobs, path, src));
    assert.ok(!matchesImport(blobs, path, src + "\\n"));
    assert.ok(!matchesImport(blobs, path + ".ts", src));
    assert.equal(findViolations([[path, src]])["bare-sleep"][path], 1);
  });
  test("conventions hold, except what the baseline lists", (t) => {
    const baseline = JSON.parse(readFileSync(REPO + BASELINE_PATH, "utf8"));
    const { found } = scan();
    t.diagnostic(scoreboard(found));
    const problems = compare(baseline, found);
    assert.equal(
      problems.length,
      0,
      `Conventions check (.agents/guides/conventions.md). New violations fail; fixed ones must leave the baseline (node tools/checks/conventions/conventions.test.mjs --write-baseline):\n${problems.join("\n")}`,
    );
  });
}
