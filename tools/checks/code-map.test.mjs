import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../..", import.meta.url));
const map = JSON.parse(readFileSync(new URL("../../spec/code-map.json", import.meta.url), "utf8"));
const tracked = new Set(execFileSync("git", ["ls-files", "-z"], { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 }).split("\0"));

function problems({ subsystems }, files) {
  const found = [];
  const ids = new Set();
  for (const { id, files: entries, invariants, docs } of subsystems) {
    if (ids.has(id)) found.push(`${id}: listed twice`);
    ids.add(id);
    for (const path of [...Object.keys(entries), ...docs]) if (!files.has(path)) found.push(`${id}: ${path} isn't a file in git`);
    for (const text of [...Object.values(entries), ...invariants]) if (!text.trim()) found.push(`${id}: empty text`);
    if (!Object.keys(entries).length || !invariants.length || !docs.length) found.push(`${id}: needs files, invariants and docs`);
  }
  return found;
}

test("every path in spec/code-map.json is a file in git", () => {
  assert.deepEqual(problems(map, tracked), [], "update spec/code-map.json in the PR that moves or removes a file");
});

test("a moved file, a folder and a repeated subsystem are reported", () => {
  const [first] = map.subsystems;
  const [path] = Object.keys(first.files);
  const without = new Set([...tracked].filter((file) => file !== path));
  assert.deepEqual(problems(map, without), [`${first.id}: ${path} isn't a file in git`]);
  assert.deepEqual(problems({ subsystems: [{ ...first, files: { scripts: "a folder" } }] }, tracked), [`${first.id}: scripts isn't a file in git`]);
  assert.deepEqual(problems({ subsystems: [first, first] }, tracked), [`${first.id}: listed twice`]);
});

test("the map stays short enough to read in one go", () => {
  assert.ok(readFileSync(new URL("../../spec/code-map.json", import.meta.url)).length <= 20_000);
});
