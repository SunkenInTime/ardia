import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import splitBaselines from "../lint-rules/split-baselines.cjs";
import "../../scripts/lib/scratch-git.mjs";

const { RATCHET, STRUCTURE, lowerRatchet, readRatchet, readStructure } = splitBaselines;
const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const notWindows = { skip: process.platform === "win32" && "drives a bash script" };
const ONE = "crates/one/src/lib.rs";
const TWO = "crates/two/src/lib.rs";
const held = (path) => `${RATCHET}/held-rule/${path}.txt`;

function treeWith(t, files) {
  const tree = mkdtempSync(join(tmpdir(), "split-baselines-"));
  t.after(() => rmSync(tree, { recursive: true, force: true }));
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(dirname(join(tree, path)), { recursive: true });
    writeFileSync(join(tree, path), text);
  }
  return tree;
}

function lintTree(t, files) {
  const tree = treeWith(t, { [ONE]: "", [TWO]: "", "crates/three/src/lib.rs": "", "tools/lint-rules/adapter-traits.json": '{"named":{},"defaults":{}}', ...files });
  for (const file of ["tools/checks/lint-patterns.sh", "tools/lint-rules/design-system.cjs", "tools/lint-rules/adapter-traits.cjs", "tools/lint-rules/split-baselines.cjs"]) cpSync(join(root, file), join(tree, file));
  mkdirSync(join(tree, "bin"));
  writeFileSync(join(tree, "bin/ast-grep"), '#!/bin/bash\n[ "$1" = scan ] || exit 0\ncase "$*" in *--filter*) exit 0 ;; esac\ncat "$FINDINGS"\n');
  chmodSync(join(tree, "bin/ast-grep"), 0o755);
  execFileSync("git", ["init", "-q", tree]);
  execFileSync("git", ["-C", tree, "-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "init"]);
  const { ARDIA_DESIGN_BASE, ...env } = process.env;
  return {
    tree,
    lint(counts, ...args) {
      const findings = Object.entries(counts).flatMap(([file, count]) => Array.from({ length: count }, (_, line) => JSON.stringify({ ruleId: "held-rule", file, lines: "x", message: "m", severity: "error", range: { start: { line } } })));
      writeFileSync(join(tree, "findings"), findings.map((finding) => `${finding}\n`).join(""));
      return spawnSync("bash", [join(tree, "tools/checks/lint-patterns.sh"), ...args], { encoding: "utf8", env: { ...env, FINDINGS: join(tree, "findings"), PATH: `${join(tree, "bin")}:${env.PATH}` } });
    },
  };
}

test("a full lint holds each file to its own count: more fails, and fewer fails until it is lowered", notWindows, (t) => {
  const { tree, lint } = lintTree(t, { [held(ONE)]: "2 first reason\n", [held(TWO)]: "1 second reason\n" });
  const exact = lint({ [ONE]: 2, [TWO]: 1 });
  assert.equal(exact.status, 0, exact.stdout + exact.stderr);
  assert.match(exact.stdout, /0 error\(s\).* 3 ratcheted/);

  const moved = lint({ [ONE]: 1, [TWO]: 2 });
  assert.equal(moved.status, 1, "room in one file is not room in another");
  assert.match(moved.stdout, /held-rule crates\/two\/src\/lib\.rs has 2 findings, tools\/lint-rules\/ratchet\/held-rule\/crates\/two\/src\/lib\.rs\.txt allows 1 \(second reason\)/);
  assert.match(moved.stdout, /held-rule crates\/one\/src\/lib\.rs dropped to 1 from 2/);

  const unlisted = lint({ [ONE]: 2, [TWO]: 1, "crates/three/src/lib.rs": 1 }, "crates");
  assert.equal(unlisted.status, 1);
  assert.match(unlisted.stdout, /error\[held-rule\]/);

  const raised = lint({ [ONE]: 3, [TWO]: 1 }, "--update-ratchet");
  assert.equal(raised.status, 1);
  assert.equal(readFileSync(join(tree, held(ONE)), "utf8"), "2 first reason\n", "an update never raises a count");

  const lowered = lint({ [ONE]: 1 }, "--update-ratchet");
  assert.equal(lowered.status, 0, lowered.stdout + lowered.stderr);
  assert.equal(readFileSync(join(tree, held(ONE)), "utf8"), "1 first reason\n");
  assert.ok(!existsSync(join(tree, RATCHET, "held-rule/crates/two")), "a file with nothing left goes, with its empty folders");
  assert.equal(lint({ [ONE]: 1 }).status, 0);
  assert.equal(lint({ [ONE]: 2 }).status, 1, "the lowered count holds");
});

test("lowering one entry leaves every other file as it is", (t) => {
  const engine = "engine/core/src/page.mm";
  const tree = treeWith(t, { [held(ONE)]: "2 first reason\n", [held(engine)]: "1 two  spaces" });
  const ratchet = readRatchet(tree);
  assert.deepEqual([...ratchet.keys()], [`held-rule ${ONE}`, `held-rule ${engine}`]);
  ratchet.get(`held-rule ${ONE}`).found.push("a");
  ratchet.get(`held-rule ${engine}`).found.push("a");
  assert.equal(lowerRatchet(ratchet, tree), 2);
  assert.equal(readFileSync(join(tree, held(ONE)), "utf8"), "1 first reason\n");
  assert.equal(readFileSync(join(tree, held(engine)), "utf8"), "1 two  spaces");
});

test("a baseline file that can't be read as counts fails instead of allowing everything", (t) => {
  for (const text of ["", "many reasons\n", "0 reason\n", "2\n", "2 reason\n3 reason\n", "<<<<<<< HEAD\n2 reason\n"]) {
    assert.throws(() => readRatchet(treeWith(t, { [held(ONE)]: text })), /must hold one line/, JSON.stringify(text));
  }
  assert.throws(() => readRatchet(treeWith(t, { [`${RATCHET}/held-rule.txt`]: "1 reason\n" })), /folder named after its rule/);
  assert.throws(() => readRatchet(treeWith(t, { [`${RATCHET}/held-rule/${ONE}`]: "1 reason\n" })), /named after its source file/);
  for (const text of ["null", "[]", '{"structBools":[4]}', "{}", '{"productionLines":"700"}', '{"productionLines":null}', '{"structBools":{"Flags":0}}', '{"productionLines":700,"structBool":{"Flags":4}}']) {
    assert.throws(() => readStructure(treeWith(t, { [STRUCTURE]: JSON.stringify({ [ONE]: JSON.parse(text) }) })), /must hold only/, text);
  }
});

test("the structure map and per-rule ratchets replace the obsolete baselines", () => {
  assert.ok(Object.keys(readStructure(root).productionLines).length > 0);
  assert.ok(readRatchet(root).size > 0);
  for (const old of ["ratchet.txt", "gpui-structure-baseline.json"]) {
    for (const folder of ["tools/lint-rules", "scripts"]) assert.ok(!existsSync(join(root, folder, old)), `nothing reads ${folder}/${old}; move its entries into ${RATCHET}/ or ${STRUCTURE}`);
  }
});

test("git keeps a baseline file whatever its source file is called", () => {
  const sources = ["crates/one/src/report.rs", "crates/one/src/build/mod.rs", "crates/one/src/output/dist/coverage/lib.rs"];
  const paths = [...sources.map(held), STRUCTURE];
  const { status, stdout, stderr } = spawnSync("git", ["-C", root, "check-ignore", "--no-index", ...paths], { encoding: "utf8" });
  assert.equal(stdout, "", "an ignored baseline passes here and is missing in CI");
  assert.equal(status, 1, stderr);
});
