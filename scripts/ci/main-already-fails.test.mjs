import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, posix } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { codeOnly } from "../lib/js-code.mjs";
import "../lib/scratch-git.mjs";
import { touches, withoutMainsFailures } from "./main-already-fails.mjs";
import { runTestFile } from "./select-root-tests.mjs";

delete process.env.NODE_TEST_CONTEXT;
const root = fileURLToPath(new URL("../../", import.meta.url));
const RULES = JSON.parse(readFileSync(join(root, "scripts/ci/main-already-fails.json"), "utf8"));

const comparesOneWholeList = (body) => {
  const code = codeOnly(body);
  const asserts = [...code.matchAll(/\bassert(?:\.(\w+))?\(/g)];
  const lists = asserts.filter(([, method]) => /^deep(?:Strict)?Equal$/.test(method));
  if (lists.length !== 1 || lists[0] !== asserts.at(-1)) return false;
  const blocks = [];
  for (const { 0: token, index } of code.matchAll(/[{}]|\b(?:return|break)\b/g)) {
    if (index > lists[0].index) break;
    if (token === "{") blocks.push(/(?:=>|\bfunction\b[^{}]*\))\s*$/.test(code.slice(0, index)));
    else if (token === "}") blocks.pop();
    else if (token === "break" || !blocks.includes(true)) return false;
  }
  return blocks.length === 0 && /(?:^|[;}])\s*$/.test(code.slice(0, lists[0].index));
};

test("a rule main may fail for everyone compares its whole list of findings last, so no finding can hide another", () => {
  assert.ok(Object.keys(RULES).length > 0);
  for (const [file, names] of Object.entries(RULES)) {
    const source = readFileSync(join(root, file), "utf8");
    for (const name of names) {
      const starts = [...source.matchAll(/^test\("((?:[^"\\]|\\.)*)"/gm)].filter(([, title]) => JSON.parse(`"${title}"`) === name);
      assert.equal(starts.length, 1, `${file} has one test "${name}"`);
      const test = source.slice(starts[0].index, source.indexOf("\n});", starts[0].index));
      const body = test.slice(test.indexOf("=> {\n") + 5);
      assert.ok(comparesOneWholeList(body), `${file}: "${name}" must collect all its findings and compare them once, as its last step`);
    }
  }
  const whole = "  const found = files.flatMap(findings);\n  assert.deepEqual(found, []);";
  assert.ok(comparesOneWholeList(`  assert.ok(files.length);\n${whole}`));
  assert.ok(comparesOneWholeList("  const found = files.flatMap((file) => {\n    if (skipped(file)) return [];\n    return findings(file);\n  });\n  for (const name of known) assert.ok(exists(name), `${name} {`);\n  assert.deepEqual(found, []);"));
  for (const body of [
    "  for (const file of files) {\n    assert.deepEqual(findings(file), []);\n  }",
    "  for (const file of files) assert.deepEqual(findings(file), []);",
    "  files.forEach((file) => {\n    assert.deepEqual(findings(file), []);\n  });",
    "  for (const file of files) {\n  assert.deepEqual(findings(file), []);\n  }",
    "  for (const file of files)\n  assert.deepEqual(findings(file), []);",
    "  if (files.some(skipped)) return;\n  const found = files.flatMap(findings);\n  assert.deepEqual(found, []);",
    "  const found = [];\n  for (const file of files) {\n    found.push(...findings(file));\n    if (found.length) break;\n  }\n  assert.deepEqual(found, []);",
    `${whole}\n  assert.ok(files.length);`,
    `${whole}\n${whole}`,
    "  assert.ok(!files.some(findings));",
  ]) assert.ok(!comparesOneWholeList(body), body);
});

test("a change to the file a finding is about is seen in the way each listed rule names it", () => {
  const samples = {
    "scripts/ci/select-root-tests.test.mjs": ["scripts/lib/new.mjs", "scripts/lib/new.mjs leaves scripts/lib/new.test.mjs out of the scoped run"],
    "scripts/ci/workflow-paths.test.mjs": [".github/workflows/linux.yml", "linux.yml on.pull_request.paths names scripts/linux/release.sh without scripts/lib/cargo-path.sh"],
    "scripts/lib/cargo-path.test.mjs": ["scripts/new.sh", 'scripts/new.sh: PATH="$HOME/.cargo/bin:$PATH"'],
    "scripts/lib/control-start.test.mjs": ["scripts/linux/new.mjs", "linux/new.mjs"],
    "scripts/lib/entry-guards.test.mjs": ["scripts/new.mjs", "scripts/new.mjs:unresolved: 3: if (script === self) {"],
    "scripts/lib/packages.test.mjs": ["scripts/ci/kani.test.mjs", "scripts/ci/kani.test.mjs: yaml"],
    "scripts/lint-pipefail-readers.test.mjs": [".github/workflows/linux.yml", ".github/workflows/linux.yml:12: head under pipefail: head -1"],
  };
  const spaced = { file: "rules.test.mjs", failures: [{ actual: ["linux release (x64).yml on.push.paths names a.sh"], expected: [] }] };
  assert.ok(touches([".github/workflows/linux release (x64).yml"], spaced), "a name with spaces");
  assert.ok(!touches([".github/workflows/release (x64).yaml"], spaced));
  assert.deepEqual(Object.keys(samples), Object.keys(RULES), "give each listed rule a real finding and the file it is about");
  for (const [file, [path, finding]] of Object.entries(samples)) {
    const seen = (changed) => touches([changed], { file, failures: [{ actual: [finding], expected: [] }] });
    assert.ok(seen(path), `${file}: ${finding}`);
    assert.ok(seen(file), `${file}: the rule itself`);
    const name = posix.basename(path);
    for (const other of [`${path}.md`, `docs/more-${name}`, `docs/${name.slice(1)}`, `docs/${name.slice(0, -1)}`, `docs/${name.split(".")[0]}`]) assert.ok(!seen(other), `${file}: ${other}`);
  }
});

test("the jobs that only plan the tests check out every file the runner loads at its start", () => {
  const imports = [...readFileSync(join(root, "scripts/ci/select-root-tests.mjs"), "utf8").matchAll(/^import .* from "(\.[^"]+)";$/gm)].map(([, path]) => posix.join("/scripts/ci", path));
  assert.ok(imports.length > 0);
  for (const workflow of ["checks", "macos-scripts"]) {
    const text = readFileSync(join(root, `.github/workflows/${workflow}.yml`), "utf8");
    assert.deepEqual(imports.filter((path) => !text.includes(`\n            ${path}\n`)), [], `${workflow}.yml: check the file out, or import it only when a test runs`);
  }
});

test("a rule main already breaks fails main and every change to its findings, not an unrelated pull request (#18436)", async () => {
  const folder = mkdtempSync(join(tmpdir(), "main-already-fails-"));
  const git = (...args) => execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@localhost", "-c", "commit.gpgsign=false", ...args], { cwd: folder, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
  const file = "rules.test.mjs";
  const rule = (list = "found", more = "") => `import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";
const found = readdirSync("src").sort().filter((name) => readFileSync("src/" + name, "utf8").includes(readFileSync("forbidden", "utf8").trim())).map((name) => (name.endsWith(".yml") ? "" : "src/") + name + " is bad");
test("no source is bad (yet)", () => { assert.deepEqual(${list}, []); });
test("the first source is good", () => { assert.ok(!found.length, "one is bad"); });
test("the sources can be read", () => { assert.ok(!readFileSync("src/c", "utf8").includes("broken")); });
${more}`;
  const put = (path, text) => {
    mkdirSync(dirname(join(folder, path)), { recursive: true });
    writeFileSync(join(folder, path), text);
  };
  const onlyList = (text) => text.replace(/^test\("the first.*\n/m, "");
  const judge = async (event, rules = { [file]: ["no source is bad (yet)"] }) => {
    const said = [];
    const outcome = await runTestFile(file, { cwd: folder });
    assert.equal(outcome.code, 1, outcome.output);
    const left = await withoutMainsFailures([outcome], { cwd: folder, event, rules, run: runTestFile, log: (line) => said.push(line) });
    assert.equal(git("worktree", "list").split("\n").length, 1);
    assert.equal(said.length, left.length ? 0 : 1);
    return left.length ? "fails" : "passes";
  };
  const pull = (edit, rules) => {
    git("checkout", "-q", "-B", "change", "main");
    edit();
    git("add", "-A");
    git("commit", "-qm", "change");
    git("checkout", "-q", "--detach", "main");
    git("merge", "-q", "--no-ff", "--no-edit", "change");
    return judge("pull_request", rules);
  };
  try {
    git("init", "-q", "-b", "main");
    for (const name of ["b", "c"]) put(`src/${name}`, "good\n");
    put("src/a", "bad\n");
    put("src/b", "good but odd\n");
    put("forbidden", "bad\n");
    put("src/w.yml", "bad\n");
    put(file, onlyList(rule()));
    git("add", "-A");
    git("commit", "-qm", "a rule and a change that breaks it");
    assert.equal(await judge("push"), "fails", "main stays strict");

    assert.equal(await pull(() => put("docs/note", "new\n")), "passes");
    assert.equal(await pull(() => put("docs/note", "new\n"), {}), "fails", "only rules on the list");
    for (const path of ["package.json", `pnpm-${"lock"}.yaml`, "apps/site/package.json", "scripts/lib/packages.mjs"]) assert.equal(await pull(() => put(path, "{}\n")), "fails", `${path}: main would run with its packages`);
    assert.equal(await pull(() => put("src/d", "bad\n")), "fails", "one more finding");
    assert.equal(await pull(() => put("src/a", "bad\nbad\n")), "fails", "more of it in a file already found");
    assert.equal(await pull(() => put("src/w.yml", "bad, still\n")), "fails", "the same in a file found by its name alone");
    assert.equal(await pull(() => { put("src/a", "good\n"); put("src/b", "bad\n"); }), "fails", "another finding instead");
    assert.equal(await pull(() => put("forbidden", "odd\n")), "fails", "a file it doesn't touch, found through another");
    assert.equal(await pull(() => put("src/c", "broken\n")), "fails", "another test fails too");
    assert.equal(await pull(() => put(file, `${onlyList(rule())}\n`)), "fails", "a change to the rule itself");
    assert.equal(await pull(() => put(file, onlyList(rule("found.concat(1)")))), "fails", "not a list of findings");

    git("checkout", "-q", "main");
    const clean = readFileSync(join(folder, file), "utf8");
    put(file, `${clean}test("the tool works", { skip: "the tool isn't installed" }, () => {});\n`);
    git("commit", "-qam", "a test that skips without a known reason");
    const ci = process.env.CI;
    process.env.CI = "true";
    assert.equal(await pull(() => put("docs/note", "new\n")), "fails", "a test that should have run");
    if (ci === undefined) delete process.env.CI;
    else process.env.CI = ci;
    git("checkout", "-q", "main");
    put(file, `${clean}test("big", () => { assert.equal(1n, 2n); });\ntest("last", () => { assert.ok(false); });\n`);
    git("commit", "-qam", "a failure that isn't JSON");
    const { failures } = await runTestFile(file, { cwd: folder });
    assert.deepEqual(failures.map(({ name }) => name), ["no source is bad (yet)", "big", "last"], "every failure is reported");
    assert.equal(await pull(() => put("docs/note", "new\n"), { [file]: ["no source is bad (yet)", "big", "last"] }), "fails", "failures without a list");

    git("checkout", "-q", "main");
    put(file, rule());
    git("commit", "-qam", "a test that stops at its first finding");
    assert.equal(await pull(() => put("docs/note", "new\n"), { [file]: ["no source is bad (yet)", "the first source is good"] }), "fails", "it can't show a second one");

    git("checkout", "-q", "-f", "main");
    for (const name of ["a", "w.yml"]) put(`src/${name}`, "good\n");
    git("commit", "-qam", "main is fixed");
    assert.equal(await pull(() => put("src/b", "bad\n"), { [file]: ["no source is bad (yet)"] }), "fails", "main passes it");
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
});
