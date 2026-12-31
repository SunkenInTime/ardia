import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { test } from "node:test";
import { read, root } from "../../../scripts/lib/gpui-source.mjs";

const ASSERTIONS = `
import ast, json, sys

def name(call):
    return getattr(call.func, "attr", getattr(call.func, "id", ""))

def looks_once(source):
    return [node.lineno for node in ast.walk(ast.parse(source))
            if isinstance(node, ast.Assert) or isinstance(node, ast.Call) and name(node).startswith("assert")
            if any(isinstance(part, ast.Call) and name(part) == "process_table" for part in ast.walk(node))]

json.dump([looks_once(source) for source in json.load(sys.stdin)], sys.stdout)
`;
const looksOnce = (sources) => JSON.parse(execFileSync("python3", ["-I", "-c", ASSERTIONS], { input: JSON.stringify(sources), encoding: "utf8" }));

test("no Python test looks once in the process table for a process it had killed, which can still be exiting", () => {
  assert.deepEqual(looksOnce([
    "self.assertNotIn(child, {pid for pid, _, _ in gpui.process_table()})",
    "self.assertNotIn(\n    child,\n    {pid for pid, _, _ in gpui.process_table()},\n    'left ) running',\n)",
    "assert child not in dict(process_table())",
    "assert (\n    child\n    not in dict(process_table())\n)",
    'for pid, parent, _ in gpui.process_table():\n    print(pid)\nself.assertEqual(alive.read(), b"")',
    'self.assertEqual(\n    alive.read(),\n    b"process_table()",\n)\nrows = gpui.process_table()',
  ]), [[1], [1], [1], [1], [], []]);
  const tests = execFileSync("git", ["ls-files", "*.test.py", "**/test_*.py"], { cwd: root, encoding: "utf8" }).split("\n").filter(Boolean);
  assert.ok(tests.includes("scripts/ci/test-runner.test.py"));
  const users = tests.filter((path) => read(path).includes("process_table"));
  const found = looksOnce(users.map(read)).flatMap((lines, index) => lines.map((line) => `${users[index]}:${line}`));
  assert.deepEqual(found, [], "give the process a pipe and read it to its end, as WindowsArchiveTest.lifeline does");
});

const waitsItself = {
  "scripts/build/linux/launch-work.test.mjs": "countLaunch stops the process family and returns once it is gone",
  "scripts/build/macos-engine-fallback.test.mjs": "macos.sh waits for the gh it started and then killed",
  "scripts/dev/agent/film-flow-visible.test.mjs": "endsWithin waits for its own child's exit, which is what the test checks",
  "scripts/perf/desktop/byte-ledger.test.mjs": "runSeries waits for its own child to close",
};
const nodeLooks = [
  /\bthrows\(\s*\(\)\s*=>\s*\{?\s*process\.kill\([^;]*?,\s*0\s*\)/g,
  /\b(?:const|let)\s+(\w+)\s*=\s*spawnSync\(\s*"ps",[^;]*\bstat=[^;]*;\s*assert\.\w+\([^;]*\b\1\b/g,
];
const nodeLooksOnce = (source) => nodeLooks.flatMap((look) => [...source.matchAll(look)]).map(({ index }) => source.slice(0, index).split("\n").length);

test("no Node test looks once for a process it had killed, unless the code under test waits for its exit (#20205)", () => {
  for (const once of [
    'assert.throws(() => process.kill(pid, 0), { code: "ESRCH" });',
    'assert.throws(\n  () => process.kill(Number(readFileSync(pid, "utf8")), 0),\n  { code: "ESRCH" },\n);',
    'const state = spawnSync("ps", ["-o", "stat=", "-p", pid], { encoding: "utf8" }).stdout.trim();\nassert.ok(!state || state.startsWith("Z"));',
  ]) assert.deepEqual(nodeLooksOnce(once), [1], once);
  for (const fine of [
    "assert.ok(await ended(pid));",
    "assert.doesNotThrow(() => process.kill(pid, 0));",
    'assert.throws(() => process.kill(pid, "SIGTERM"));\nassert.equal(left, 0);',
  ]) assert.deepEqual(nodeLooksOnce(fine), [], fine);
  const tests = execFileSync("git", ["ls-files", "*.test.mjs", "*.test.cjs"], { cwd: root, encoding: "utf8" }).split("\n").filter(Boolean);
  assert.ok(tests.includes("scripts/ci/checks-action.test.mjs"));
  const found = tests.flatMap((path) => nodeLooksOnce(read(path)).map((line) => ({ path, line })));
  assert.deepEqual(found.filter(({ path }) => !waitsItself[path]).map(({ path, line }) => `${path}:${line}`), [], "wait for it with ended() from scripts/lib/ended.mjs");
  assert.deepEqual(Object.keys(waitsItself).filter((path) => !found.some((look) => look.path === path)), [], "remove the exceptions that no longer look once");
});
