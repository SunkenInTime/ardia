const fs = require("node:fs");
const { dirname, join, posix } = require("node:path");

const RATCHET = "tools/lint-rules/ratchet";
const STRUCTURE = "tools/checks/invariants/structure-baselines.json";

function entries(root, folder, ending, inside = "") {
  const here = posix.join(folder, inside);
  if (!fs.existsSync(join(root, here))) return [];
  return fs.readdirSync(join(root, here), { withFileTypes: true }).filter(({ name }) => !name.startsWith(".")).flatMap((entry) => {
    const path = posix.join(inside, entry.name);
    if (entry.isDirectory()) return entries(root, folder, ending, path);
    if (!path.endsWith(ending)) throw new Error(`${folder}/${path} must be named after its source file, plus ${ending}`);
    return [path.slice(0, -ending.length)];
  }).sort();
}

const isCount = (value) => Number.isInteger(value) && value > 0;

function readRatchet(root = ".") {
  return new Map(entries(root, RATCHET, ".txt").map((entry) => {
    const [rule, ...path] = entry.split("/");
    const file = `${RATCHET}/${entry}.txt`;
    const [, count, reason] = /^([1-9]\d*) (\S[^\r\n]*)\r?\n?$/.exec(fs.readFileSync(join(root, file), "utf8")) ?? [];
    if (!count || !path.length) throw new Error(`${file} must hold one line, "<count> <reason>", in a folder named after its rule`);
    return [`${rule} ${path.join("/")}`, { file, limit: Number(count), reason, found: [] }];
  }));
}

function lowerRatchet(ratchet, root = ".") {
  let kept = 0;
  for (const { file, limit, reason, found } of ratchet.values()) {
    const path = join(root, file);
    if (found.length) kept += 1;
    if (found.length >= limit) continue;
    if (found.length) {
      fs.writeFileSync(path, `${found.length} ${reason}\n`);
      continue;
    }
    fs.rmSync(path);
    for (let folder = dirname(path); folder !== join(root, RATCHET) && !fs.readdirSync(folder).length; folder = dirname(folder)) fs.rmdirSync(folder);
  }
  return kept;
}

function readStructure(root = ".") {
  const ceilings = { productionLines: {}, structBools: {} };
  const baselines = JSON.parse(fs.readFileSync(join(root, STRUCTURE), "utf8"));
  const isRecord = (value) => value !== null && typeof value === "object" && !Array.isArray(value);
  if (!isRecord(baselines)) throw new Error(`${STRUCTURE} must map source paths to baselines`);
  for (const [path, baseline] of Object.entries(baselines)) {
    const file = `${STRUCTURE} entry for ${path}`;
    if (!isRecord(baseline)) throw new Error(`${file} must hold only an object of counts`);
    const { productionLines, structBools = {}, ...unknown } = baseline;
    if (!isRecord(structBools)) throw new Error(`${file} must hold only named struct counts in structBools`);
    const counts = [...(productionLines === undefined ? [] : [productionLines]), ...Object.values(structBools)];
    if (!counts.length || !counts.every(isCount) || Object.keys(unknown).length) {
      throw new Error(`${file} must hold only a productionLines count, structBools counts by struct name, or both`);
    }
    if (productionLines !== undefined) ceilings.productionLines[path] = productionLines;
    for (const [name, count] of Object.entries(structBools)) ceilings.structBools[`${path}::${name}`] = count;
  }
  return ceilings;
}

module.exports = { RATCHET, STRUCTURE, lowerRatchet, readRatchet, readStructure };
