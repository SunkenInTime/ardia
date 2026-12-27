import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const REPO = fileURLToPath(new URL("../../", import.meta.url));
const read = (path) => readFileSync(join(REPO, path), "utf8").replace(/\r\n/g, "\n");
const agentCheck = read(".github/workflows/agent-check.yml");
const gpui = read(".github/workflows/gpui.yml");
const rustEnv = read(".github/actions/rust-env/action.yml");
const gpuiTests = read("scripts/ci/gpui-tests.py");
const GPUI_JOB = { ubuntu: "linux", macos: "macos" };
const CACHE_JOB = { macos: "macos" };
const LOCK = "0123abcd";
const SHA = "f".repeat(40);

function job(text, name) {
  const found = text.match(new RegExp(`\\n  ${name}:\\n((?:(?:    .*)?\\n)+?)(?=  [a-z-]+:\\n|$)`));
  assert.ok(found, `gpui.yml has a ${name} job`);
  return found[1];
}

function runBlock(text, id, indent) {
  const found = text.match(new RegExp(`- id: ${id}\\n[\\s\\S]*?run: \\|\\n((?:${" ".repeat(indent)}.*\\n)+)`));
  assert.ok(found, `a step with id ${id}`);
  return found[1].split("\n").map((line) => line.slice(indent)).join("\n");
}

function stepEnv(text, id) {
  const found = text.match(new RegExp(`- id: ${id}\\n(?: {8}if: .*\\n)?(?: {8}timeout-minutes: \\d+\\n)? {8}env:\\n((?: {10}.*\\n)+)`));
  assert.ok(found, `step ${id} has an env block`);
  return Object.fromEntries([...found[1].matchAll(/^ {10}([A-Z_]+): (.+)$/gm)].map(([, key, value]) => [key, value]));
}

function forRunner(value, runner) {
  const either = value.match(/^\$\{\{ \(inputs\.runner == '(\w+)' \|\| inputs\.runner == '(\w+)'\) && '([^']*)' \|\| '([^']*)' \}\}$/);
  if (either) return either.slice(1, 3).includes(runner) ? either[3] : either[4];
  const chosen = value.match(/^\$\{\{ inputs\.runner == '(\w+)' && '([^']*)' \|\| '([^']*)' \}\}$/);
  if (chosen) return runner === chosen[1] ? chosen[2] : chosen[3];
  return value.replace(/^"(.*)"$/, "$1");
}

function profileEnv(block, runner, profile) {
  return Object.fromEntries([...block.matchAll(new RegExp(`^ {6}(CARGO_PROFILE_${profile}_[A-Z_]+): (.+)$`, "gm"))].map(([, key, value]) => [key, forRunner(value, runner)]));
}

function cachePaths(block) {
  return [...block.matchAll(/^ +(~\/\.cargo\/\S+|target)$/gm)].map(([, path]) => path);
}

function outputs(script, env) {
  const dir = mkdtempSync(join(tmpdir(), "agent-check-cache-"));
  try {
    writeFileSync(join(dir, "rust-toolchain.toml"), '[toolchain]\nchannel = "1.100.0"\n');
    const out = join(dir, "out");
    writeFileSync(out, "");
    const run = spawnSync("bash", ["-eo", "pipefail", "-c", script], { cwd: dir, encoding: "utf8", env: { PATH: process.env.PATH, GITHUB_OUTPUT: out, GITHUB_SHA: SHA, ...env } });
    assert.equal(run.status, 0, run.stderr);
    return Object.fromEntries(readFileSync(out, "utf8").trim().split("\n").map((line) => line.split(/=(.*)/s).slice(0, 2)));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

const restore = agentCheck.match(/- id: cargo-cache\n[\s\S]*?- uses: actions\/cache\/restore@\S+\n(?: {8}if: .*\n)?(?: {8}timeout-minutes: \d+\n)? {8}with:\n((?: {10}.*\n)+)/)?.[1];

test("the Agent check run restores the cache key the GPUI job saves on main for macOS and mounts the read-only sticky disk for Ubuntu", () => {
  assert.ok(restore, "agent-check.yml restores the Cargo cache right after the cargo-cache step");
  const restoreKeys = [...restore.matchAll(/^ {12}\$\{\{ steps\.cargo-cache\.outputs\.main \}\}-(.*)$/gm)].map(([, rest]) => rest);
  assert.deepEqual(restoreKeys, ["${{ hashFiles('rust-toolchain.toml', 'Cargo.lock') }}-", ""], "restore-keys are main's lockfile prefix, then any main key");
  assert.match(gpui, /lock_hash: \$\{\{ hashFiles\('rust-toolchain\.toml', 'Cargo\.lock'\) \}\}/, "gpui.yml hashes the same files into its key");
  const agentKey = runBlock(agentCheck, "cargo-cache", 10);
  const prefixes = stepEnv(agentCheck, "cargo-cache");
  const saveKey = runBlock(rustEnv, "key", 8);
  for (const [runner, jobName] of Object.entries(CACHE_JOB)) {
    const prefix = job(gpui, jobName).match(/cache_prefix: (\S+)/)?.[1];
    assert.ok(prefix, `gpui.yml's ${jobName} job names a cache prefix`);
    const xcode = runner === "macos" ? "17A400" : "";
    for (const environment of ["self-hosted", "github-hosted"]) {
      const saved = outputs(saveKey, { PREFIX: prefix, XCODE: xcode, LOCK, TOOLCHAIN: "", RUNNER_ENVIRONMENT: environment });
      const savedKey = `${saved.base}-${saved.main_scope}`;
      const main = outputs(agentKey, { PREFIX: forRunner(prefixes.PREFIX, runner), XCODE: xcode }).main;
      assert.ok(savedKey.startsWith(`${main}-${LOCK}-`), `${runner} on ${environment}: ${savedKey} starts with the restore prefix ${main}-${LOCK}-`);
    }
  }
  const gpuiLinux = job(gpui, "linux");
  const gpuiStickyKey = gpuiLinux.match(/useblacksmith\/stickydisk@\S+\n\s+with:\n\s+key: (\S+)\n\s+path: (\S+)/);
  assert.ok(gpuiStickyKey, "gpui.yml's linux job mounts a sticky disk");
  const agentSticky = agentCheck.match(/useblacksmith\/stickydisk@\S+\n(?:\s+timeout-minutes: \d+\n)?\s+with:\n\s+key: (\S+)\n\s+path: (\S+)\n\s+commit: "false"/);
  assert.ok(agentSticky, "agent-check.yml mounts the Linux sticky disk strictly read-only (commit: false)");
  assert.equal(agentSticky[1], gpuiStickyKey[1], "agent-check.yml reads the same sticky disk key gpui.yml writes on main");
  assert.equal(agentSticky[2], gpuiStickyKey[2], "agent-check.yml mounts the sticky disk at the same path so Cargo paths stay identical");
  assert.match(gpuiLinux, /use_mold: "true"/, "gpui.yml's linux job links with mold");
  assert.match(agentCheck, /if command -v mold >\/dev\/null;\s*then\s*\n\s*linker=mold/, "agent-check.yml links with mold on Linux so sticky-disk Cargo fingerprints match");
  const incremental = agentCheck.match(/^ {6}CARGO_INCREMENTAL: (.+)$/m)[1];
  for (const [runner, jobName] of Object.entries(GPUI_JOB)) {
    assert.match(job(gpui, jobName), /^ {6}CARGO_INCREMENTAL: "1"$/m, `gpui.yml's ${jobName} job builds incrementally`);
    assert.equal(forRunner(incremental, runner), "1", `agent-check.yml matches gpui.yml's CARGO_INCREMENTAL on ${runner}`);
  }
  assert.equal(forRunner(incremental, "windows"), "0");
  assert.match(agentCheck, /mv target\/macos-incremental target\/debug\/incremental/, "agent-check.yml reuses the incremental state the macOS job saved");
  assert.match(agentCheck, /echo "CARGO_PROFILE_DEV_DEBUG=0"/, "agent-check.yml matches gpui.yml's dev debug setting on ubuntu");
  assert.match(agentCheck, /echo "CARGO_PROFILE_DEV_OPT_LEVEL=0"/, "agent-check.yml matches gpui.yml's dev opt-level on ubuntu");
});

test("the Agent check run restores the same paths the GPUI macOS job saves", () => {
  const defaults = rustEnv.match(/ {2}cache_path:\n {4}default: \|\n((?: {6}.*\n)+)/)?.[1];
  assert.deepEqual(cachePaths(restore), cachePaths(defaults), "macOS saves rust-env's default paths");
});

test("the Agent check run builds tests with the Cargo profile the GPUI job cached, so restored artifacts stay fresh", () => {
  const agentEnv = agentCheck.match(/\n {4}env:\n((?: {6}.*\n)+)/)[1];
  for (const [runner, jobName] of Object.entries({ ...GPUI_JOB, windows: "windows-build", "windows-latest": "windows-build", "windows-arm": "windows-build" })) {
    const cached = profileEnv(job(gpui, jobName), "unused", "TEST");
    assert.ok(Object.keys(cached).length, `gpui.yml's ${jobName} job sets its test profile`);
    assert.deepEqual(profileEnv(agentEnv, runner, "TEST"), cached, `${runner} matches gpui.yml's ${jobName} job`);
  }
  assert.deepEqual(profileEnv(agentEnv, "macos", "DEV"), {}, "debug builds a run sends back, such as scripts/build-gpui-macos.sh's, keep their debug info");
  const overrides = [...gpuiTests.matchAll(/profile\.test\.package\.([\w-]+)\.opt-level=(\d+)/g)].flatMap(([, name, level]) => [name, level]);
  assert.ok(overrides.length, "gpui-tests.py raises some packages' test opt-level");
  assert.match(gpuiTests, /CARGO_PROFILE_TEST_OPT_LEVEL"\) == "0"/, "gpui-tests.py raises them only at test opt-level 0");
  const written = agentCheck.match(/if \[ "\$CARGO_PROFILE_TEST_OPT_LEVEL" = 0 \]; then\n.*\n\s+printf '\[profile\.test\.package\.%s\]\\nopt-level = %s\\n' ([\w -]+) >>/);
  assert.ok(written, "agent-check.yml writes the same package overrides at test opt-level 0");
  assert.deepEqual(written[1].trim().split(/\s+/), overrides);
});
