import assert from "node:assert/strict";
import { test } from "node:test";
import { workflows } from "./workflows.mjs";

const { jobs } = workflows["_os-windows"];
const { build, check, clippy } = jobs;
const CHECKS = [
  "Test Authenticode verification",
  "Test update verifier builds",
  "Windows engine inputs",
  "Select Windows test crates",
  "Native tests",
];
const LINT = "cargo clippy --locked --workspace --exclude 'gpui*' --no-deps --all-targets -- -D warnings";
const SAVE = "github.ref == 'refs/heads/main' && github.event_name != 'pull_request'";
const rustEnv = (job) => job.steps.find((step) => step.uses === "./.github/actions/rust-env");
const saveIndex = (job) => job.steps.findIndex((step) => step.uses === "./.github/actions/rust-cache-save");

test("Windows CI runs its x64 checks beside the app build, not before it", () => {
  assert.ok(check, "the checks need their own job");
  assert.equal(check.if, "inputs.mode == 'ci'");
  assert.equal(check.needs, undefined);
  assert.equal(build.needs, undefined);
  assert.equal(check["runs-on"], "blacksmith-16vcpu-windows-2025");
  assert.equal(check["continue-on-error"], undefined);
  const names = check.steps.map((step) => step.name).filter((name) => CHECKS.includes(name));
  assert.deepEqual(names, CHECKS);
  for (const step of check.steps.filter(({ name }) => CHECKS.includes(name))) {
    assert.equal(step.if, undefined, step.name);
    assert.equal(step["continue-on-error"], undefined, step.name);
  }
  for (const step of build.steps) assert.ok(!CHECKS.includes(step.name), step.name + " makes the app build wait");
  assert.doesNotMatch(JSON.stringify(build.steps), /cargo (?:clippy|test)|test-runner\.py/);
});

test("Windows Clippy runs in its own job beside the native tests", () => {
  assert.ok(clippy, "Clippy needs its own job");
  assert.equal(clippy.if, "inputs.mode == 'ci'");
  assert.equal(clippy.needs, undefined);
  assert.equal(clippy["runs-on"], "blacksmith-16vcpu-windows-2025");
  assert.equal(clippy["continue-on-error"], undefined);
  const owners = Object.entries(jobs).filter(([, job]) => /cargo clippy/.test(JSON.stringify(job.steps)));
  assert.deepEqual(owners.map(([id]) => id), ["clippy"], "only the clippy job lints");
  const lints = clippy.steps.filter((step) => step.run?.includes("cargo clippy"));
  assert.equal(lints.length, 1);
  assert.equal(lints[0].run, LINT);
  assert.equal(lints[0].if, undefined);
  assert.equal(lints[0]["continue-on-error"], undefined);
  assert.doesNotMatch(JSON.stringify(clippy.steps), /test-runner\.py (?!prune-test-programs\\n)/);
});

test("the Windows checks run every command the serial job ran", () => {
  const run = (name) => check.steps.find((step) => step.name === name).run.trimEnd();
  assert.equal(run("Test Authenticode verification"), "scripts/build/windows/verify-authenticode.test.ps1");
  assert.equal(run("Test update verifier builds"), "scripts/build/windows/update-verify.test.ps1");
  assert.match(run("Windows engine inputs"), /native_hosts_test\.cc -o [\s\S]*\n& "\$env:RUNNER_TEMP\/native_hosts_test\.exe"$/);
  assert.match(run("Native tests"), /test-runner\.py windows "\$REPORT" [\s\S]*\n.*test-runner\.py verify-windows "\$REPORT"$/);
});

test("a Windows release still builds both CPUs without waiting for the CI checks", () => {
  assert.equal(build.if, "inputs.mode == 'ci' || inputs.mode == 'release'");
  assert.equal(jobs.package.needs, "build");
  assert.equal(jobs.sign.needs, "package");
  assert.deepEqual(jobs.test.needs, ["build", "sign"]);
  assert.equal(build.steps.find((step) => step.name === "Build Windows application").if, undefined);
});

test("the Windows checks, Clippy and the app build never save the same Cargo cache", () => {
  const app = rustEnv(build).with.cache_prefix.replace("${{ matrix.cpu }}", "x64");
  const checks = rustEnv(check).with;
  assert.equal(checks.cache_prefix, app + "-check");
  assert.equal(checks.fallback_cache_prefix, app, "a missing check cache starts from the app build's");
  assert.equal(checks.cache_window_hours, "1", "at most one main run an hour pays for the save");
  const lint = rustEnv(clippy).with;
  assert.equal(lint.cache_prefix, app + "-clippy");
  assert.equal(lint.fallback_cache_prefix, checks.cache_prefix, "a missing Clippy cache starts from the check job's");
  assert.equal(lint.cache_window_hours, "1");
  assert.equal(lint.components, checks.components, "both jobs share one cached toolchain");
  for (const job of [build, check, clippy]) {
    const save = job.steps[saveIndex(job)];
    assert.equal(save.if, SAVE);
    for (const key of ["key_prefix", "lock", "save", "main_scope"]) assert.equal(save.with[key], "${{ steps.rust.outputs." + key + " }}");
  }
});

test("each Windows Cargo cache holds only what its own job reuses", () => {
  const drop = build.steps.findIndex((step) => step.run === "rm -rf target/debug target/windows-incremental");
  assert.ok(drop > build.steps.findIndex((step) => step.name === "Build Windows application") && drop < saveIndex(build));
  assert.equal(build.steps[drop].if, `inputs.mode == 'ci' && ${SAVE} && steps.rust.outputs.save == 'true'`, "a release keeps its restored target folder");
  const pack = check.steps[saveIndex(check) - 1];
  assert.equal(pack.if, SAVE + " && steps.rust.outputs.save == 'true'");
  const lines = pack.run.split("\n");
  assert.equal(lines[0], "rm -rf target/release target/x86_64-pc-windows-msvc");
  assert.equal(lines[1], "if [[ -d target/debug/incremental ]]; then python -I scripts/ci/test-runner.py stage-windows-incremental debug; fi");
  assert.ok(pack.run.includes('echo "$GITHUB_WORKSPACE/.github/actions/rust-cache-save/windows" >> "$GITHUB_PATH"'));
  const trim = clippy.steps[saveIndex(clippy) - 1];
  assert.equal(trim.if, pack.if);
  assert.deepEqual(trim.run.split("\n").slice(0, 2), [
    "rm -rf target/release target/x86_64-pc-windows-msvc target/windows-incremental",
    "python -I scripts/ci/test-runner.py prune-test-programs",
  ]);
  assert.ok(trim.run.includes('echo "$GITHUB_WORKSPACE/.github/actions/rust-cache-save/windows" >> "$GITHUB_PATH"'));
});
