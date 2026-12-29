import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { PYTHON_SCRIPT_PATTERN } from "./ci/select-root-tests.mjs";

const root = fileURLToPath(new URL("..", import.meta.url));

const LEFT = new Set([
  "apps/dashboard/pipeline/ch_sync.py",
  "scripts/dev/agent/film-gnome",
  "scripts/ci/test-runner.py",
  "engine/scripts/ci/artifact_store.py",
  "engine/scripts/ci/mtime_rescue.py",
  "engine/scripts/ci/snapshot_index.py",
  "engine/scripts/ci/sync_tree_win.py",
  "engine/scripts/ci/tripwire.py",
  "engine/scripts/fetch_ranges.py",
  "scripts/build/linux/interruptible.py",
  "scripts/build/linux/linux_formats.py",
  "scripts/build/linux/publish_engine.py",
  "scripts/release/official-plugins.py",
  "scripts/release/swift-shims.py",
]);

const LOCK_CALL = /\b(?:flock|lockf)\((?:[^()]|\([^()]*\))*\)/g;
const missesInterrupts = (source) => /PoolExecutor\(/.test(source) || (source.match(LOCK_CALL) ?? []).some((call) => /\bLOCK_(?:EX|SH)\b/.test(call) && !/\bLOCK_NB\b/.test(call));

test("no new Python script waits for a thread pool or a file lock that Ctrl-C can't end", () => {
  for (const [line, misses] of [
    ["with ThreadPoolExecutor(max_workers=2) as pool:", true],
    ["with concurrent.futures.ProcessPoolExecutor() as pool:", true],
    ["interruptible.at_once(work, items, 2)", false],
    ["fcntl.flock(lock, fcntl.LOCK_EX)", true],
    ["fcntl.flock(lock.fileno(), fcntl.LOCK_SH)", true],
    ["fcntl.flock(lock, fcntl.LOCK_NB | fcntl.LOCK_EX)", false],
    ["fcntl.flock(lock, fcntl.LOCK_UN)", false],
    ["fcntl.flock(\n    lock,\n    fcntl.LOCK_EX,\n)", true],
    ["fcntl.flock(\n    lock,\n    fcntl.LOCK_EX | fcntl.LOCK_NB,\n)", false],
  ]) assert.equal(missesInterrupts(`import os\n${line}\n`), misses, line);
  const listed = spawnSync("git", ["ls-files", "-z", "--", ":!third_party"], { cwd: root, encoding: "utf8", maxBuffer: 1 << 26 });
  assert.equal(listed.status, 0, listed.stderr);
  const scripts = listed.stdout.split("\0").filter((file) => PYTHON_SCRIPT_PATTERN.test(file) && !/(^|\/)(tests\/|test_)|[._]test\.py$/.test(file) && statSync(join(root, file), { throwIfNoEntry: false })?.isFile());
  const missing = scripts.filter((file) => {
    if (LEFT.has(file)) return false;
    const source = readFileSync(join(root, file), "utf8");
    return (file.endsWith(".py") || /^#!.*python/.test(source)) && missesInterrupts(source);
  });
  assert.ok(scripts.includes("scripts/build/linux/package.py"));
  assert.deepEqual(missing, [], "run jobs with at_once in scripts/build/linux/interruptible.py, and poll for a file lock with LOCK_NB");
});
