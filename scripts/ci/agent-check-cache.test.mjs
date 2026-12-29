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
const ciWorkflow = read(".github/workflows/ci.yml");
const macosWorkflow = read(".github/workflows/_os-macos.yml");
const linuxWorkflow = read(".github/workflows/_os-linux.yml");
const rustEnv = read(".github/actions/rust-env/action.yml");
const LOCK = "0123abcd";
const SHA = "f".repeat(40);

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

function cachePaths(block) {
  return [...block.matchAll(/^ +(~\/\.cargo\/\S+|target)$/gm)].map(([, path]) => path);
}

function outputs(script, env) {
  const dir = mkdtempSync(join(tmpdir(), "agent-check-cache-"));
  try {
    writeFileSync(join(dir, "rust-toolchain.toml"), '[toolchain]\nchannel = "1.100.0"\n');
    const out = join(dir, "out");
    const ghEnv = join(dir, "env");
    writeFileSync(out, "");
    writeFileSync(ghEnv, "");
    const run = spawnSync("bash", ["-eo", "pipefail", "-c", script], {
      cwd: dir,
      encoding: "utf8",
      env: { PATH: process.env.PATH, GITHUB_OUTPUT: out, GITHUB_ENV: ghEnv, GITHUB_SHA: SHA, ...env },
    });
    assert.equal(run.status, 0, run.stderr);
    return {
      out: Object.fromEntries(readFileSync(out, "utf8").trim().split("\n").filter(Boolean).map((line) => line.split(/=(.*)/s).slice(0, 2))),
      env: Object.fromEntries(readFileSync(ghEnv, "utf8").trim().split("\n").filter(Boolean).map((line) => line.split(/=(.*)/s).slice(0, 2))),
    };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

test("agent-check restores workspace Cargo caches for macOS and Ubuntu, plus legacy caches and sticky disk", () => {
  assert.match(agentCheck, /inputs\.runner == 'ubuntu' && 'blacksmith-8vcpu-ubuntu-2404'/);
  const saveKey = runBlock(rustEnv, "key", 8);
  const macKey = runBlock(agentCheck, "cargo-cache", 10);
  const macEnv = stepEnv(agentCheck, "cargo-cache");
  const linuxKey = runBlock(agentCheck, "linux-cargo-cache", 10);
  const linuxEnv = stepEnv(agentCheck, "linux-cargo-cache");

  const ciPrefix = ciWorkflow.match(/^\s+cache_prefix:\s*(.+)$/m)?.[1].trim();
  const macosPrefix = macosWorkflow.match(/^\s+cache_prefix:\s*(.+)$/m)?.[1].trim();
  const linuxPrefix = linuxWorkflow.match(/^\s+cache_prefix:\s*(.+)$/m)?.[1].trim();
  assert.equal(ciPrefix, "workspace-${{ runner.os }}-${{ runner.arch }}");
  assert.equal(macosPrefix, "workspace-${{ runner.os }}-${{ runner.arch }}");
  assert.equal(linuxPrefix, "workspace-${{ runner.os }}-${{ runner.arch }}-package");
  assert.notEqual(linuxPrefix, ciPrefix, "Linux packaging uses its own cache namespace so it never overwrites the workspace test cache");

  for (const environment of ["self-hosted", "github-hosted"]) {
    const macSaved = outputs(saveKey, { PREFIX: "workspace-macOS-ARM64", XCODE: "17A400", LOCK, TOOLCHAIN: "", RUNNER_ENVIRONMENT: environment }).out;
    const macSavedKey = `${macSaved.base}-${macSaved.main_scope}`;
    const macMain = outputs(macKey, { PREFIX: macEnv.PREFIX, LEGACY_PREFIX: macEnv.LEGACY_PREFIX, XCODE: "17A400" }).out.main;
    assert.ok(macSavedKey.startsWith(`${macMain}-${LOCK}-`), `macOS on ${environment}: ${macSavedKey} starts with ${macMain}-${LOCK}-`);

    const linuxSaved = outputs(saveKey, { PREFIX: "workspace-Linux-X64", XCODE: "", LOCK, TOOLCHAIN: "", RUNNER_ENVIRONMENT: environment }).out;
    const linuxSavedKey = `${linuxSaved.base}-${linuxSaved.main_scope}`;
    const linuxMain = outputs(linuxKey, { PREFIX: linuxEnv.PREFIX }).out.main;
    assert.ok(linuxSavedKey.startsWith(`${linuxMain}-${LOCK}-`), `Linux on ${environment}: ${linuxSavedKey} starts with ${linuxMain}-${LOCK}-`);
    assert.ok(!linuxSavedKey.startsWith("workspace-Linux-X64-package-"), "agent checks restore the workspace test cache, not the packaging cache");
  }

  assert.match(
    agentCheck,
    /useblacksmith\/stickydisk@\S+\n(?:\s+timeout-minutes: \d+\n)?\s+with:\n\s+key: gpui-linux-build-v1\n\s+path: \/home\/runner\/\.gpui-cache\/linux\n\s+commit: 'false'/,
    "legacy Linux branches mount the read-only sticky disk"
  );
  assert.match(agentCheck, /\.agent-check-tools\/scripts\/ci\/linux-sticky\.sh prepare "\$sticky"/);
  assert.match(agentCheck, /\.agent-check-tools\/scripts\/ci\/linux-sticky\.sh discard \/home\/runner\/\.gpui-cache\/linux stop-leftovers/);
  assert.match(agentCheck, /mv target\/macos-incremental target\/debug\/incremental/);
  assert.match(agentCheck, /\.agent-check-tools\/scripts\/ci\/cache-times\.py restore "\$AGENT_SHA" "\$times"/);
});

test("agent-check restores the exact Cargo paths rust-env saves", () => {
  const defaults = rustEnv.match(/ {2}cache_path:\n {4}default: \|\n((?: {6}.*\n)+)/)?.[1];
  const restores = [...agentCheck.matchAll(/- uses: actions\/cache\/restore@\S+\n(?: {8}if: .*\n)?(?: {8}timeout-minutes: \d+\n)? {8}with:\n((?: {10}.*\n)+)/g)];
  assert.equal(restores.length, 3, "Linux workspace, macOS workspace, and macOS legacy restores");
  for (const [, block] of restores) {
    assert.deepEqual(cachePaths(block), cachePaths(defaults));
  }
});

test("agent-check matches workspace compiler fingerprints and keeps legacy overrides gated to legacy branches", () => {
  const jobEnv = agentCheck.match(/\n {4}env:\n((?: {6}.*\n)+)/)[1];
  for (const key of ["CARGO_INCREMENTAL", "CARGO_PROFILE_TEST_DEBUG", "CARGO_PROFILE_TEST_OPT_LEVEL", "CARGO_PROFILE_TEST_CODEGEN_UNITS", "CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS"]) {
    assert.doesNotMatch(jobEnv, new RegExp(`^ {6}${key}:`, "m"), `workspace runs inherit ci.yml/_os-macos.yml defaults instead of setting ${key} globally`);
  }
  const layoutScript = runBlock(agentCheck, "layout", 10);
  const workspaceResult = outputs(layoutScript, { AGENT_RUNNER: "ubuntu" });
  assert.equal(workspaceResult.out.legacy, "false");
  assert.deepEqual(workspaceResult.env, { AGENT_LEGACY: "false" });
  const linuxWorkspaceCache = outputs(runBlock(agentCheck, "linux-cargo-cache", 10), { PREFIX: "workspace-Linux-X64" });
  assert.deepEqual(linuxWorkspaceCache.env, {}, "workspace Linux runs leave dev profile defaults matching ci.yml");

  const legacyScript = `mkdir -p crates/ardia-app\n${layoutScript}`;
  const legacyMac = outputs(legacyScript, { AGENT_RUNNER: "macos" });
  assert.equal(legacyMac.out.legacy, "true");
  assert.equal(legacyMac.env.CARGO_INCREMENTAL, "1");
  assert.equal(legacyMac.env.CARGO_PROFILE_TEST_OPT_LEVEL, "0");
  assert.equal(legacyMac.env.CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS, "-C link-arg=-Wl,-no_deduplicate");

  const legacyLinux = outputs(legacyScript, { AGENT_RUNNER: "ubuntu" });
  assert.equal(legacyLinux.out.legacy, "true");
  assert.equal(legacyLinux.env.CARGO_INCREMENTAL, "1");
  assert.equal(legacyLinux.env.CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS, undefined);

  assert.match(agentCheck, /if \[ "\$\{AGENT_LEGACY:-false\}" = true \] && \[ "\$\{CARGO_PROFILE_TEST_OPT_LEVEL:-\}" = 0 \]; then/);
  assert.match(agentCheck, /if \[ "\$\{AGENT_LEGACY:-false\}" = true \] && \[ "\$\(uname -s\)" = Linux \]; then/);
  assert.match(agentCheck, /printf '\[profile\.test\.package\.%s\]\\nopt-level = %s\\n' gpui 1 ardia-state 2 ardia-sync 2 ardia-sync-merge 2 >>/);
});
