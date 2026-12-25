const fs = require("node:fs");
const { join, relative, resolve } = require("node:path");

const LIST = "tools/lint-rules/adapter-traits.json";
const OS_FILE = /(?:^|\/)(?:macos|linux|windows|unix|platform|posix|non_unix)(?:\/|\.rs$)/;
const TEST_FILE = /(?:^|\/)(?:tests?|proofs|fake|mock|conformance)(?:\/|\.rs$)|_tests?\.rs$/;
const TRAIT = /^[ \t]*(?:pub(?:\([^)]*\))?\s+)?(?:unsafe\s+)?trait\s+(\w+)/gm;
const IMPL = /^[ \t]*(?:unsafe\s+)?impl\b[^{;]*?\b(\w+)(?:<[^{;]*?>)?\s+for\s/gm;
const MEMBER = /\bfn\s+(?<method>\w+)|\bconst\s+(?<constant>\w+)\s*:[^=]*=/;
const LITERALS = /\bb?r(#*)"[\s\S]*?"\1|b?"(?:\\[\s\S]|[^"\\])*"|b?'(?:\\.|[^'\\\n])'|\/\/[^\n]*|\/\*[\s\S]*?\*\//g;

function defaultsIn(text, from) {
  const names = [];
  let start = text.indexOf("{", from) + 1;
  let depth = 1;
  let constant = false;
  for (let at = start; at < text.length && depth > 0; at += 1) {
    const ch = text[at];
    if (ch === "{" && depth === 1) {
      const member = text.slice(start, at).match(MEMBER)?.groups;
      constant ||= Boolean(member?.constant);
      if (member?.method) names.push(member.method);
    }
    if (ch === ";" && depth === 1) {
      const value = text.slice(start, at).match(MEMBER)?.groups.constant;
      if (value) names.push(value);
      start = at + 1;
      constant = false;
    }
    if ("{([".includes(ch)) depth += 1;
    if ("})]".includes(ch)) {
      depth -= 1;
      if (ch === "}" && depth === 1 && !constant) start = at + 1;
    }
  }
  return [...new Set(names)].sort();
}

function rustFiles(dir, out = []) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (entry.name === "target") continue;
    const path = join(dir, entry.name);
    if (entry.isDirectory()) rustFiles(path, out);
    else if (entry.name.endsWith(".rs")) out.push(path);
  }
  return out;
}

const crateOf = (file) => file.split("/")[1];

function osFilesOf(trait, traits, files) {
  if (traits.filter(({ name }) => name === trait.name).length === 1) return files;
  const uses = ({ file, text }, { key }) => crateOf(file) === crateOf(key) || new RegExp(`\\b${crateOf(key).replaceAll("-", "_")}\\b`).test(text);
  const rivals = traits.filter((other) => other.name === trait.name && other !== trait);
  return files.filter((file) => uses(file, trait) || !rivals.some((other) => uses(file, other)));
}

function adapterTraits(root, named = {}) {
  const traits = [];
  const osFiles = new Map();
  for (const path of rustFiles(resolve(root, "crates"))) {
    const file = relative(root, path).replace(/\\/g, "/");
    if (TEST_FILE.test(file)) continue;
    const source = fs.readFileSync(path, "utf8");
    if (!/\btrait\b|\bfor\b/.test(source)) continue;
    const text = source.replace(LITERALS, '""');
    for (const found of text.matchAll(TRAIT)) traits.push({ key: `${file}::${found[1]}`, name: found[1], defaults: defaultsIn(text, found.index) });
    if (!OS_FILE.test(file)) continue;
    for (const name of new Set([...text.matchAll(IMPL)].map((found) => found[1]))) osFiles.set(name, [...(osFiles.get(name) ?? []), { file, text }]);
  }
  return new Map(traits.filter((trait) => Object.hasOwn(named, trait.key) || osFilesOf(trait, traits, osFiles.get(trait.name) ?? []).length > 1).map(({ key, defaults }) => [key, defaults]));
}

function check(root) {
  const { named, defaults } = JSON.parse(fs.readFileSync(resolve(root, LIST), "utf8"));
  const found = adapterTraits(root, named);
  const errors = [];
  for (const key of Object.keys(named)) if (!found.has(key)) errors.push(`${LIST} names ${key}, which is gone; delete the entry`);
  for (const [key, names] of found) {
    for (const name of names) {
      if (defaults[key]?.includes(name)) continue;
      errors.push(`${key} is implemented once per OS and gives ${name} a default, so an OS that leaves it out does nothing without a word; remove the default and write it for every OS`);
    }
  }
  for (const [key, names] of Object.entries(defaults)) {
    for (const name of names) if (!found.get(key)?.includes(name)) errors.push(`${LIST} lists ${key} ${name}, which has no default any more; delete the entry, the list only shrinks`);
  }
  return { errors, traits: found.size, defaults: Object.values(defaults).flat().length };
}

module.exports = { adapterTraits, check };

if (require.main === module) {
  const { errors, traits, defaults } = check(process.cwd());
  for (const error of errors) console.log(`error[adapter-trait-default]: ${error}`);
  console.log(`adapter-traits: ${errors.length} error(s), ${defaults} listed default(s) in ${traits} OS adapter trait(s)`);
  process.exit(errors.length > 0 ? 1 : 0);
}
