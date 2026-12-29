import design from "../lint-rules/design-system.cjs";
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import "../../scripts/lib/scratch-git.mjs";

const setForAnotherRepository = execFileSync("git", ["rev-parse", "--local-env-vars"], { encoding: "utf8" }).trim().split("\n");
for (const name of [...setForAnotherRepository, "ARDIA_DESIGN_BASE"]) delete process.env[name];

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const notWindows = { skip: process.platform === "win32" && "drives a bash script" };

function lint(t, brokenRule, ...args) {
  const tree = mkdtempSync(join(tmpdir(), "lint-patterns-"));
  t.after(() => rmSync(tree, { recursive: true, force: true }));
  mkdirSync(join(tree, "scripts"));
  mkdirSync(join(tree, "bin"));
  mkdirSync(join(tree, "crates"));
  cpSync(join(root, "tools/checks/lint-patterns.sh"), join(tree, "tools/checks/lint-patterns.sh"));
  for (const file of ["design-system.cjs", "split-baselines.cjs"]) cpSync(join(root, "tools/lint-rules", file), join(tree, "tools/lint-rules", file));
  execFileSync("git", ["init", "-q", tree]);
  execFileSync("git", ["-C", tree, "-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "init"]);
  writeFileSync(
    join(tree, "bin/ast-grep"),
    `#!/bin/bash
[ "$2" = -c ] && [ "$3" = .config/sgconfig.yml ] || exit 2
echo "$1" >> "${join(tree, "calls")}"
if [ "$1" = test ]; then
  echo "PASS a-good-rule  ..."
  [ -z "${brokenRule}" ] || { echo "FAIL ${brokenRule}  .M"; exit 4; }
fi
`,
  );
  chmodSync(join(tree, "bin/ast-grep"), 0o755);
  const result = spawnSync("bash", [join(tree, "tools/checks/lint-patterns.sh"), ...args, "crates"], { encoding: "utf8", env: { ...process.env, PATH: `${join(tree, "bin")}:${process.env.PATH}` } });
  const calls = join(tree, "calls");
  return { ...result, calls: existsSync(calls) ? readFileSync(calls, "utf8").trim().split("\n") : [] };
}

test("a rule that fails its own test fails the lint, with or without --test", notWindows, (t) => {
  for (const args of [[], ["--test"]]) {
    const { status, stdout, stderr, calls } = lint(t, "a-new-rule", ...args);
    assert.equal(status, 1, stderr);
    assert.match(stdout, /^FAIL a-new-rule/m);
    assert.doesNotMatch(stdout, /PASS/);
    assert.match(stderr, /fails its own test/);
    assert.deepEqual(calls, ["test"], "nothing is scanned with a broken rule");
  }
});

test("with every rule test passing the lint goes on to scan, with or without --test", notWindows, (t) => {
  for (const args of [[], ["--test"]]) {
    const { status, stdout, stderr, calls } = lint(t, "", ...args);
    assert.equal(status, 0, stderr);
    assert.match(stdout, /lint-patterns: 0 error\(s\)/);
    assert.deepEqual(calls, ["test", "scan"]);
  }
});

test("every rule that names third_party/gpui is in the scan of that folder", () => {
  const rules = join(root, "tools/lint-rules/rules");
  const listed = readFileSync(join(root, "tools/checks/lint-patterns.sh"), "utf8").match(/^gpui_rules='\^\(([^)]*)\)\$'$/m)[1].split("|");
  const names = readdirSync(rules).filter((file) => /^files:\n(?:[ \t].*\n)*?[ \t]+- "?third_party\/gpui\//m.test(readFileSync(join(rules, file), "utf8"))).map((file) => file.replace(/\.yml$/, ""));
  assert.ok(names.includes("x11-sync-on-another-connection"));
  assert.deepEqual(names.filter((name) => !listed.includes(name)), [], "add these to gpui_rules in tools/checks/lint-patterns.sh");
});

test("moving the UI crate keeps inherited lines and still catches edits and later renames", (t) => {
  const tree = mkdtempSync(join(tmpdir(), "design-move-"));
  t.after(() => rmSync(tree, { recursive: true, force: true }));
  const git = (...args) => execFileSync("git", ["-C", tree, "-c", "user.name=t", "-c", "user.email=t@t", ...args]);
  git("init", "-q");
  mkdirSync(join(tree, "crates/ardia-ui/src"), { recursive: true });
  const source = "fn inherited() {}\nfn unchanged() {}\nfn before() {}\n";
  writeFileSync(join(tree, "crates/ardia-ui/src/view.rs"), source);
  git("add", ".");
  git("commit", "-qm", "old UI");
  git("mv", "crates/ardia-ui", "crates/ui");
  writeFileSync(join(tree, "crates/ui/src/view.rs"), source.replace("before", "after"));
  assert.deepEqual(design.changedLines(tree, "HEAD").get("crates/ui/src/view.rs"), [[2, 3]]);
  git("commit", "-qam", "new UI");
  git("mv", "crates/ui/src/view.rs", "crates/ui/src/renamed.rs");
  assert.deepEqual(design.changedLines(tree, "HEAD").get("crates/ui/src/renamed.rs"), [[0, 3]]);
});
