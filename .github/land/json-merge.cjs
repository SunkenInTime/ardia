#!/usr/bin/env node
const fs = require("node:fs");
const { isDeepStrictEqual } = require("node:util");

const MERGED_FILES = [
  "crates/ui/src/settings/whats_sent.json",
  "tools/checks/security/boundaries.json",
];

class Conflict extends Error {}

const ABSENT = Symbol("absent");
const IDENTITY_KEYS = ["id", "key", "name", "title", "file", "event"];

function isObject(value) {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function keyOf(item) {
  return JSON.stringify(item);
}

function matchedIndexes(base, side) {
  const baseKeys = base.map(keyOf);
  const sideKeys = side.map(keyOf);
  const rows = baseKeys.length;
  const columns = sideKeys.length;
  const lengths = Array.from({ length: rows + 1 }, () => new Uint32Array(columns + 1));
  for (let row = rows - 1; row >= 0; row -= 1) {
    for (let column = columns - 1; column >= 0; column -= 1) {
      lengths[row][column] = baseKeys[row] === sideKeys[column] ? lengths[row + 1][column + 1] + 1 : Math.max(lengths[row + 1][column], lengths[row][column + 1]);
    }
  }
  const matches = new Map();
  let row = 0;
  let column = 0;
  while (row < rows && column < columns) {
    if (baseKeys[row] === sideKeys[column]) {
      matches.set(row, column);
      row += 1;
      column += 1;
    } else if (lengths[row + 1][column] >= lengths[row][column + 1]) row += 1;
    else column += 1;
  }
  return matches;
}

function insertedTogether(ours, theirs, where) {
  const unmatched = new Map();
  for (const item of ours) unmatched.set(keyOf(item), (unmatched.get(keyOf(item)) || 0) + 1);
  const theirsOnly = [];
  for (const item of theirs) {
    const count = unmatched.get(keyOf(item)) || 0;
    if (count) unmatched.set(keyOf(item), count - 1);
    else theirsOnly.push(item);
  }
  const matched = theirs.length - theirsOnly.length;
  if (matched && theirsOnly.length && matched < ours.length) throw new Conflict(`${where}: both sides inserted some of the same items at one place`);
  if (matched && !theirsOnly.length && matched === ours.length && !isDeepStrictEqual(ours, theirs)) throw new Conflict(`${where}: both sides inserted the same items in a different order`);
  return [...ours, ...theirsOnly];
}

function mergeChunk(base, ours, theirs, where) {
  if (isDeepStrictEqual(ours, theirs)) return ours;
  if (isDeepStrictEqual(base, ours)) return theirs;
  if (isDeepStrictEqual(base, theirs)) return ours;
  if (!base.length) return insertedTogether(ours, theirs, where);
  throw new Conflict(`${where}: both sides changed the same items in this list`);
}

function diff3(base, ours, theirs, where) {
  const toOurs = matchedIndexes(base, ours);
  const toTheirs = matchedIndexes(base, theirs);
  const merged = [];
  let atBase = 0;
  let atOurs = 0;
  let atTheirs = 0;
  for (let anchor = 0; anchor <= base.length; anchor += 1) {
    const stable = anchor < base.length && toOurs.has(anchor) && toTheirs.has(anchor) && toOurs.get(anchor) >= atOurs && toTheirs.get(anchor) >= atTheirs;
    if (!stable && anchor < base.length) continue;
    const ourEnd = anchor < base.length ? toOurs.get(anchor) : ours.length;
    const theirEnd = anchor < base.length ? toTheirs.get(anchor) : theirs.length;
    merged.push(...mergeChunk(base.slice(atBase, anchor), ours.slice(atOurs, ourEnd), theirs.slice(atTheirs, theirEnd), where));
    if (anchor < base.length) merged.push(base[anchor]);
    atBase = anchor + 1;
    atOurs = ourEnd + 1;
    atTheirs = theirEnd + 1;
  }
  return merged;
}

function identityField(...lists) {
  for (const field of IDENTITY_KEYS) {
    const usable = lists.every((list) => {
      const values = list.map((item) => (isObject(item) && typeof item[field] === "string" ? item[field] : null));
      return !values.includes(null) && new Set(values).size === values.length;
    });
    if (usable && lists.some((list) => list.length)) return field;
  }
  return null;
}

function sharedOrder(list, field, keep) {
  return list.map((item) => item[field]).filter((key) => keep.has(key));
}

function mergeKeyed(base, ours, theirs, field, where) {
  const index = (list) => new Map(list.map((item) => [item[field], item]));
  const [baseByKey, ourByKey, theirByKey] = [index(base), index(ours), index(theirs)];
  const shared = new Set([...baseByKey.keys()].filter((key) => ourByKey.has(key) && theirByKey.has(key)));
  const baseOrder = sharedOrder(base, field, shared);
  const ourOrder = sharedOrder(ours, field, shared);
  const theirOrder = sharedOrder(theirs, field, shared);
  const ourMoved = !isDeepStrictEqual(baseOrder, ourOrder);
  const theirMoved = !isDeepStrictEqual(baseOrder, theirOrder);
  if (ourMoved && theirMoved && !isDeepStrictEqual(ourOrder, theirOrder)) throw new Conflict(`${where}: both sides reordered this list differently`);
  if (theirMoved && !ourMoved) return mergeKeyed(base, theirs, ours, field, where);
  const order = ours.map((item) => item[field]);
  theirs.forEach((item, position) => {
    const key = item[field];
    if (ourByKey.has(key) || baseByKey.has(key)) return;
    let at = -1;
    for (let back = position - 1; back >= 0 && at === -1; back -= 1) {
      const found = order.indexOf(theirs[back][field]);
      if (found !== -1) at = found + 1;
    }
    for (let ahead = position + 1; ahead < theirs.length && at === -1; ahead += 1) {
      const found = order.indexOf(theirs[ahead][field]);
      if (found !== -1) at = found;
    }
    order.splice(at === -1 ? order.length : at, 0, key);
  });
  for (const key of baseByKey.keys()) if (!order.includes(key) && theirByKey.has(key)) order.push(key);
  const merged = [];
  for (const key of order) {
    const pick = (map) => (map.has(key) ? map.get(key) : ABSENT);
    const value = merge(pick(baseByKey), pick(ourByKey), pick(theirByKey), `${where}[${field}=${JSON.stringify(key)}]`);
    if (value !== ABSENT) merged.push(value);
  }
  return merged;
}

function mergeArrays(base, ours, theirs, where) {
  const baseList = Array.isArray(base) ? base : [];
  const field = identityField(baseList, ours, theirs);
  if (field) return mergeKeyed(baseList, ours, theirs, field, where);
  const merged = diff3(baseList, ours, theirs, where);
  const clash = clashingIdentity(merged, []);
  if (clash) throw new Conflict(`${where}: two different items share ${clash}`);
  return merged;
}

function clashingIdentity(inserted, base) {
  for (const field of IDENTITY_KEYS) {
    const seen = new Map();
    for (const item of [...base, ...inserted]) {
      if (!isObject(item) || typeof item[field] !== "string") continue;
      const other = seen.get(item[field]);
      if (other && !isDeepStrictEqual(other, item)) return `${field} "${item[field]}"`;
      seen.set(item[field], item);
    }
  }
  return null;
}

function setOwn(object, key, value) {
  Object.defineProperty(object, key, { value, enumerable: true, writable: true, configurable: true });
}

function isSorted(keys) {
  for (let index = 1; index < keys.length; index += 1) if (keys[index - 1] > keys[index]) return false;
  return true;
}

function mergeObjects(base, ours, theirs, where) {
  const baseObject = isObject(base) ? base : {};
  const keys = [...Object.keys(ours)];
  for (const key of Object.keys(theirs)) if (!Object.prototype.hasOwnProperty.call(ours, key)) keys.push(key);
  for (const key of Object.keys(baseObject)) if (!keys.includes(key)) keys.push(key);
  const result = {};
  for (const key of keys) {
    const pick = (object) => (Object.prototype.hasOwnProperty.call(object, key) ? object[key] : ABSENT);
    const value = merge(pick(baseObject), pick(ours), pick(theirs), `${where}.${key}`);
    if (value !== ABSENT) setOwn(result, key, value);
  }
  const ourKeys = Object.keys(ours);
  if (ourKeys.length > 1 && isSorted(ourKeys) && isSorted(Object.keys(theirs))) {
    const sorted = {};
    for (const key of Object.keys(result).sort()) setOwn(sorted, key, result[key]);
    return sorted;
  }
  return result;
}

function merge(base, ours, theirs, where = "$") {
  if (isDeepStrictEqual(ours, theirs)) return ours;
  if (isDeepStrictEqual(base, ours)) return theirs;
  if (isDeepStrictEqual(base, theirs)) return ours;
  if (ours === ABSENT || theirs === ABSENT) throw new Conflict(`${where}: one side removed what the other changed`);
  if (isObject(ours) && isObject(theirs) && (base === ABSENT || isObject(base))) return mergeObjects(base, ours, theirs, where);
  if (Array.isArray(ours) && Array.isArray(theirs) && (base === ABSENT || Array.isArray(base))) return mergeArrays(base === ABSENT ? [] : base, ours, theirs, where);
  throw new Conflict(`${where}: both sides set different values`);
}

function indentOf(text) {
  const match = /^\{\r?\n([ \t]+)\S/.exec(text);
  return match ? match[1] : 2;
}

function mergeTexts(baseText, ourText, theirText) {
  const parse = (text, side) => {
    try {
      return JSON.parse(text);
    } catch (error) {
      throw new Conflict(`${side} isn't valid JSON: ${error.message}`);
    }
  };
  const merged = merge(baseText.trim() ? parse(baseText, "the common ancestor") : ABSENT, parse(ourText, "ours"), parse(theirText, "theirs"));
  const trailing = /\n$/.test(ourText) ? "\n" : "";
  return JSON.stringify(merged, null, indentOf(ourText)) + trailing;
}

function main(argv) {
  const [basePath, ourPath, theirPath, name] = argv;
  try {
    const text = mergeTexts(fs.readFileSync(basePath, "utf8"), fs.readFileSync(ourPath, "utf8"), fs.readFileSync(theirPath, "utf8"));
    fs.writeFileSync(ourPath, text);
    return 0;
  } catch (error) {
    if (!(error instanceof Conflict)) throw error;
    process.stderr.write(`json-merge ${name || ourPath}: ${error.message}\n`);
    return 1;
  }
}

if (require.main === module) process.exitCode = main(process.argv.slice(2));

module.exports = { MERGED_FILES, Conflict, merge, mergeTexts, main };
