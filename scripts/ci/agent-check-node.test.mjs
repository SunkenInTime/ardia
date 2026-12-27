import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";

const YAML = requirePackage("yaml");
const REPO = fileURLToPath(new URL("../../", import.meta.url));
const script = join(REPO, "scripts/ci/agent-check-node.sh");
const notWindows = { skip: process.platform === "win32" && "drives bash scripts" };
const dir = mkdtempSync(join(tmpdir(), "agent-check-node-"));
test.after(() => rmSync(dir, { recursive: true, force: true }));
for (const [path, text] of Object.entries({
  "crates/plain/Cargo.toml": "",
  "crates/plain/src/lib.rs": 'const SITE: &str = "node of a tree";\n',
  "crates/starts-node/Cargo.toml": "",
  "crates/starts-node/tests/it.rs": 'Command::new("node");\n',
  "crates/runs-module/Cargo.toml": "",
  "crates/runs-module/src/lib.rs": 'join("scripts/check.mjs");\n',
  "third_party/gpui/gpui/Cargo.toml": "",
})) {
  mkdirSync(dirname(join(dir, path)), { recursive: true });
  writeFileSync(join(dir, path), text);
}

function needed(command, cwd = dir) {
  const result = spawnSync("bash", ["--norc", script], { cwd, encoding: "utf8", env: { PATH: process.env.PATH, AGENT_COMMAND: command } });
  assert.equal(result.status, 0, result.stderr);
  return result.stdout;
}

test("a plain cargo command that can't start Node skips it", notWindows, () => {
  for (const command of [
    "cargo fmt --check",
    "cargo clippy --locked -p starts-node --all-targets -- -D warnings",
    "cargo check --workspace",
    "cargo build -p starts-node",
    "cargo test --locked -p plain --lib reopen -- --nocapture",
    "cargo test --package gpui",
    "env RUST_BACKTRACE=1 cargo test -p plain",
    "RUST_BACKTRACE=1 cargo test -p plain -p gpui",
  ]) assert.equal(needed(command), "needed=false\n", command);
});

test("anything that starts Node, or that can't be read, still gets Node and ast-grep", notWindows, () => {
  for (const command of [
    "",
    "node --test x.test.mjs",
    "npm test",
    "npx ast-grep scan",
    "scripts/gpui-checks.sh --crates plain clippy",
    "scripts/lint-patterns.sh --test",
    "bash lab/steps.sh",
    "python3 -I x.py",
    "bash -c cargo\\ fmt\\;\\ node\\ x",
    "cargo fmt; node x",
    "cargo fmt && node x",
    "cargo fmt $(node x)",
    "cargo fmt\nnode x",
    "cargo run -p plain",
    "cargo xtask",
    "cargo +nightly test -p plain",
    "cargo test",
    "cargo test --workspace",
    "cargo test -p plain --workspace",
    "cargo test -p",
    "cargo test -p missing",
    "cargo test -p starts-node",
    "cargo test -p runs-module",
    "cargo test -p plain -p starts-node",
    "env -u X cargo fmt",
  ]) assert.equal(needed(command), "needed=true\n", JSON.stringify(command));
});

test("the real crates whose tests start Node keep it", notWindows, () => {
  for (const name of ["ardia-app", "ardia-engine", "ardia-omnibox", "ardia-state", "ardia-telemetry", "ardia-webkit"]) {
    assert.equal(needed(`cargo test -p ${name}`, REPO), "needed=true\n", name);
  }
  assert.equal(needed("cargo test -p ardia-sync-merge", REPO), "needed=false\n");
});

test("agent-check installs Node and ast-grep unless main's copy of the script says no", () => {
  const { steps } = YAML.parse(readFileSync(join(REPO, ".github/workflows/agent-check.yml"), "utf8")).jobs.run;
  const at = steps.findIndex((step) => step.id === "node");
  assert.match(steps[at].run, /^\.agent-check-tools\/scripts\/ci\/agent-check-node\.sh \| tee -a "\$GITHUB_OUTPUT"$/);
  const gated = steps.filter((step) => step.if === "steps.node.outputs.needed != 'false'");
  assert.deepEqual(gated.map((step) => step.uses?.split("@")[0] ?? step.name), ["actions/setup-node", "ast-grep for the lint step"]);
  for (const step of gated) assert.ok(steps.indexOf(step) > at);
  assert.ok(steps.findIndex((step) => step.id === "command") > steps.indexOf(gated[1]));
});

test("the workflow still sets what lets worktree-setup install packages on its machines, and its Node brings corepack and our pnpm", () => {
  const read = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), "utf8");
  const workflow = read(".github/workflows/agent-check.yml");
  assert.match(workflow, /^ {6}AGENT_NONCE: \$\{\{ inputs\.nonce \}\}$/m);
  assert.match(workflow, /^ {10}node-version: 24$/m, "Node 25 no longer brings corepack: install pnpm another way first");
  assert.match(JSON.parse(read("package.json")).packageManager, /^pnpm@\d+\.\d+\.\d+/);
});
