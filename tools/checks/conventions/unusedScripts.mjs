import { posix } from "node:path";

const SCRIPT = /^(?:scripts|tools\/checks)\/.*\.(?:mjs|cjs|js|sh|py|ps1|swift|cc|c|mm|m)$/;
const FOUND_BY_FOLDER = /\.test\.\w+$|(?:^|\/)test_[^/]+\.py$|^tools\/checks\/invariants\/[^/]+\.mjs$|\/(?:__init__|sitecustomize)\.py$/;
const NEVER_A_CALLER = /^third_party\/|(?:^|\/)(?:pnpm-lock\.yaml|Cargo\.lock)$|\.(?:png|jpe?g|webp|gif|ico|icns|tiff|mp4|mov|wav|mp3|woff2?|ttf|otf|pdf|zip|gz|xz|zst|patch)$/i;
const LIKELY_CALLER = /^(?:scripts|tools\/checks|\.github|\.agents|package\.json)/;
const FILE_PATH = /(?<![\w$])(?:[\w.-]+\/)*[\w.-]+\.(?:mjs|cjs|js|sh|py|ps1|swift|cc|c|mm|m)(?![\w-])/g;
const PYTHON = /\.py$|(?:^|\/)[^./]+$/;
const PYTHON_IMPORT = /^[ \t]*(?:from|import)[ \t][^\n]+/gm;

function scriptsNamed(reference, caller, sharing) {
  if (sharing.length < 2) return sharing;
  const beside = posix.join(posix.dirname(caller), reference);
  if (sharing.includes(beside)) return [beside];
  const tail = reference.split("/").slice(reference.split("/").findLastIndex((part) => part === "." || part === "..") + 1).join("/");
  return sharing.filter((path) => `/${path}`.endsWith(`/${tail}`) || `/${tail}`.endsWith(`/${path}`));
}

export function unusedScripts(paths, read) {
  const scripts = paths.filter((path) => SCRIPT.test(path) && !FOUND_BY_FOLDER.test(path));
  const byName = Map.groupBy(scripts, (path) => posix.basename(path));
  const unnamed = new Set(scripts);
  const callers = paths.filter((path) => !NEVER_A_CALLER.test(path));
  const likely = callers.filter((path) => LIKELY_CALLER.test(path));
  for (const path of new Set([...likely, ...callers])) {
    if (!unnamed.size) break;
    const text = read(path);
    const references = [...text.matchAll(FILE_PATH)].map(([reference]) => reference);
    if (PYTHON.test(path)) for (const [line] of text.matchAll(PYTHON_IMPORT)) references.push(...line.match(/\w+/g).map((word) => `${word}.py`));
    for (const reference of references) {
      const sharing = byName.get(posix.basename(reference));
      if (sharing) for (const script of scriptsNamed(reference, path, sharing)) if (script !== path) unnamed.delete(script);
    }
  }
  return [...unnamed].sort();
}
