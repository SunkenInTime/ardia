import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import splitBaselines from "../../lint-rules/split-baselines.cjs";
import { checkRustStructure, overOnMain } from "../../../scripts/lib/rust-structure.mjs";
import "../../../scripts/lib/scratch-git.mjs";

test("a limit main already broke fails main and the change that adds to it, not every pull request (#18423)", () => {
  const folder = mkdtempSync(join(tmpdir(), "structure-main-"));
  const run = (...args) => execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@localhost", "-c", "commit.gpgsign=false", ...args], { cwd: folder, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
  const [big, small, own, suite] = ["big", "small", "own", "small/suite"].map((name) => `crates/demo/src/${name}.rs`);
  const flags = (count) => `struct Flags { ${"abcdefgh".slice(0, count).split("").map((name) => `${name}: bool`).join(", ")} }\n`;
  const code = (top, bottom, bools = 4) => "fn top() {}\n".repeat(top) + flags(bools) + "fn kept() {}\n".repeat(600) + "fn bottom() {}\n".repeat(bottom);
  const put = (path, text) => {
    mkdirSync(dirname(join(folder, path)), { recursive: true });
    writeFileSync(join(folder, path), text);
  };
  const limits = (productionLines, bools = 4) => put(splitBaselines.STRUCTURE, JSON.stringify({ [big]: { productionLines, structBools: { Flags: bools } } }));
  const branch = (name, from, edit) => {
    run("checkout", "-q", "-B", name, from);
    edit();
    run("add", "-A");
    run("commit", "-qm", name);
  };
  const long = "fn one() {}\n".repeat(601);
  const gated = "#[cfg(test)]\nmod suite;\n";
  const text = (path) => readFileSync(join(folder, path), "utf8");
  const judge = (event) => checkRustStructure([big, small, own, suite], splitBaselines.readStructure(folder), text, overOnMain({ cwd: folder, event, source: text }));
  const pull = (name, from, edit, into = "main") => {
    branch(name, from, edit);
    run("checkout", "-q", "--detach", into);
    run("merge", "-q", "--no-ff", "--no-edit", name);
    return () => judge("pull_request");
  };
  try {
    run("init", "-q", "-b", "main");
    run("commit", "-q", "--allow-empty", "-m", "empty");
    branch("main", "HEAD", () => { put(big, code(0, 0)); put(small, gated); put(own, `#![cfg(test)]\n${long}`); put(suite, long); limits(603); });
    const start = run("rev-parse", "HEAD");
    assert.deepEqual(pull("top", start, () => put(big, code(2, 0)))(), [], "the first one passes alone");
    assert.deepEqual(pull("bottom", start, () => put(big, code(0, 2)))(), [], "so does the second");
    run("checkout", "-q", "main");
    for (const name of ["top", "bottom"]) {
      run("merge", "-q", "--squash", name);
      run("commit", "-qm", `${name} lands`);
    }
    run("update-ref", "refs/remotes/origin/main", "main");
    assert.throws(() => judge("push"), /big\.rs 605 exceeds 603/, "main itself goes red");

    const over = [`${big} 605 exceeds 603`];
    assert.deepEqual(pull("elsewhere", start, () => put(small, `${gated}fn two() {}\n`))(), over);
    assert.deepEqual(pull("trims-a-bit", "main", () => put(big, code(1, 2)))(), [`${big} 604 exceeds 603`]);
    assert.deepEqual(pull("trims-enough", "main", () => put(big, code(1, 1)))(), []);
    assert.throws(pull("adds-a-line", "main", () => put(big, code(3, 2))), /606 exceeds 603/);
    assert.throws(pull("adds-a-field", "main", () => put(big, code(2, 2, 5))), /Flags 5 exceeds 4/);
    assert.throws(pull("lowers-the-limit", "main", () => limits(602)), /605 exceeds 602/);
    assert.throws(pull("lowers-another-limit", "main", () => limits(603, 3)), /Flags 4 exceeds 3/);
    assert.throws(pull("adds-a-long-file", "main", () => put(small, gated + long)), /small\.rs 603 exceeds 600/);
    assert.throws(pull("ships-a-test-file", "main", () => put(own, long)), /own\.rs 601 exceeds 600/, "main never counted it");
    assert.throws(pull("ships-a-test-module", "main", () => put(small, "mod suite;\n")), /suite\.rs 601 exceeds 600/, "nor an unchanged file its parent kept to tests");

    const twins = (one, two) => put(small, `${gated}mod a { ${flags(one)} }\nmod b { ${flags(two)} }\n`);
    branch("twins", "main", () => { twins(5, 4); limits(605); });
    assert.deepEqual(pull("swaps-the-twins", "twins", () => twins(4, 5), "twins")(), ["Flags 4 exceeds 3", "Flags 5 exceeds 3"].map((over) => `${small}::${over}`));
    assert.throws(pull("grows-the-smaller-twin", "twins", () => twins(5, 5), "twins"), /small\.rs::Flags 5 exceeds 3/, "one struct excuses one struct");

    run("checkout", "-q", "elsewhere");
    run("rebase", "-q", "main");
    assert.deepEqual(judge(undefined), over, "the same on a rebased branch outside CI");
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
});
