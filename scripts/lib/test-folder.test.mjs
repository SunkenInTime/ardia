import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, readdirSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import test from "node:test";
import { testFolder } from "./test-folder.mjs";

const helper = JSON.stringify(new URL("./test-folder.mjs", import.meta.url).href);

function run(parent, body, env = {}) {
  const text = `import { testFolder } from ${helper}; import { mkdirSync, writeFileSync } from "node:fs"; import { join } from "node:path"; ${body}`;
  const clean = { ...process.env, TMPDIR: parent, TEMP: parent, TMP: parent };
  delete clean.ARDIA_KEEP_TEST_FOLDERS;
  return spawnSync(process.execPath, ["--input-type=module", "-e", text], { encoding: "utf8", env: { ...clean, ...env } });
}
const twoFolders = 'const a = testFolder("one-"); mkdirSync(join(a, "deep")); writeFileSync(join(a, "deep/file"), "x"); testFolder("two-", a); testFolder("three-");';

test("every folder is deleted when the test file ends, also when it ends in an error", () => {
  for (const [ending, status] of [["", 0], ["throw new Error('made-up')", 1], ["process.exit(3)", 3]]) {
    const parent = testFolder("test-folder-");
    const ended = run(parent, `${twoFolders} ${ending}`);
    assert.equal(ended.status, status, ended.stderr);
    assert.deepEqual(readdirSync(parent), []);
  }
});

test("only its own folders are deleted", () => {
  const parent = testFolder("test-folder-");
  assert.equal(run(parent, `${twoFolders} mkdirSync(join(${JSON.stringify(parent)}, "one-of-somebody-else"));`).status, 0);
  assert.deepEqual(readdirSync(parent), ["one-of-somebody-else"]);
});

test("ARDIA_KEEP_TEST_FOLDERS keeps them and says where they are", () => {
  const parent = testFolder("test-folder-");
  const ended = run(parent, twoFolders, { ARDIA_KEEP_TEST_FOLDERS: "1" });
  assert.equal(readdirSync(parent).length, 2);
  assert.match(ended.stderr, /kept for debugging:\n.*one-/);
});

test("a folder is made in the parent it is given, with its prefix", () => {
  const parent = testFolder("test-folder-");
  const inside = testFolder("inside-", parent);
  assert.equal(dirname(inside), parent);
  assert.match(basename(inside), /^inside-.{6}$/);
  assert.ok(existsSync(join(parent, basename(inside))));
});
