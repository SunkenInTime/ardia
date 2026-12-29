import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { changeBase, gitIn } from "../../../scripts/lib/change-base.mjs";
import { root } from "../../../scripts/lib/gpui-source.mjs";
import { codeOnly } from "../../../scripts/lib/js-code.mjs";

const OLD_FILE = "tools/checks/invariants.test.mjs";
const FOLDER = "tools/checks/invariants";
const git = gitIn(root);
const checks = (source) => {
  const code = codeOnly(source);
  return [...code.matchAll(/(?<![.\w])test(?:\.\w+)?\(\s*(["'`])( *)\1/g)].map((call) => {
    const start = call.index + call[0].length;
    const end = code.slice(start).search(/\n\s*\}\);|\n\s*test\b/);
    return { title: source.slice(start - call[2].length - 1, start - 1), body: source.slice(start, end < 0 ? source.length : start + end) };
  });
};
const added = (before, now) => {
  const left = checks(before);
  const isNew = (same) => (check) => {
    const at = left.findIndex((old) => same(old, check));
    if (at >= 0) left.splice(at, 1);
    return at < 0;
  };
  return checks(now)
    .filter(isNew((old, check) => old.title === check.title && old.body === check.body))
    .filter(isNew((old, check) => old.title === check.title))
    .filter(isNew((old, check) => old.body === check.body))
    .map(({ title }) => title);
};

test("a new check gets its own file, so two pull requests never add theirs at the same spot", () => {
  const { merge, base } = changeBase();
  const knowsTheFolder = (commit) => git("cat-file", "-e", `${commit}:${FOLDER}`) !== null;
  if (!base || !knowsTheFolder(base) || !knowsTheFolder(merge ? "HEAD^2" : "HEAD")) return;
  const before = git("show", `${base}:${OLD_FILE}`);
  assert.ok(before, `${OLD_FILE} can't be read at ${base}`);
  const now = readFileSync(join(root, OLD_FILE), "utf8");
  assert.deepEqual(added(before, now), [], `move each new check to its own file in ${FOLDER}/, which runs by itself`);
});

test("the rule for new checks sees every added check, and lets one be edited, renamed or moved away", () => {
  const one = 'test("one", () => {\n  assert.ok(first);\n});\n';
  const two = 'test("a \\"quoted\\" two", () => {\n  assert.ok(second);\n});\n';
  const before = one + two;
  for (const check of ['test("new", () => {});\n', "test('new', () => {\n});\n", "test(`new`, () => {\n});\n", '  test(\n    "new",\n    () => {\n    });\n', 'test.skip("new", () => {\n});\n', 'if (process.platform === "darwin") test("new", () => {});\n']) {
    assert.deepEqual(added(before, before + check), ["new"], check);
    assert.deepEqual(added(before, check + before), ["new"], check);
    assert.deepEqual(added(before, one + check), ["new"], `${check} in place of another`);
  }
  assert.deepEqual(added(before, before + one), ["one"], "a copy under the same name is a new check");
  assert.deepEqual(added(before, one), []);
  assert.deepEqual(added(before, one.replace("first", "changed") + two), []);
  assert.deepEqual(added(before, one.replace('"one"', '"renamed"') + two), []);
  assert.deepEqual(added(before, two + one), []);
  for (const line of ['assert.ok(pattern.test("not a check"));\n', `const fixture = ' test("fixture", () => {});';\n`, 'const fixture = `\ntest("fixture", () => {\n});\n`;\n', '// test("off", () => {});\n', 'const pattern = /["\'] test("a")/;\n']) assert.deepEqual(added(before, line + before), [], line);
});
