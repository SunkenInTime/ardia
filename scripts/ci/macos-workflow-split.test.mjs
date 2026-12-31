import assert from "node:assert/strict";
import { test } from "node:test";
import { workflows } from "./workflows.mjs";

const { jobs } = workflows["_os-macos"];
const { build, clippy, scripts } = jobs;
const RUN_MAC = "node scripts/ci/select-root-tests.mjs --run-mac";
const CHECKS = [
  "node --test engine/tests/invisible-window-pin.test.mjs",
  "cargo clippy --locked --workspace --exclude 'gpui*' --no-deps --all-targets -- -D warnings",
  "cargo test --locked -p gpui_platform --no-run",
];
const SAVE = "github.ref == 'refs/heads/main' && github.event_name != 'pull_request'";
const commands = (job) => job.steps.flatMap((step) => step.run?.split("\n") ?? []);
const rustEnv = (job) => job.steps.find((step) => step.uses === "./.github/actions/rust-env");
const saveIndex = (job) => job.steps.findIndex((step) => step.uses === "./.github/actions/rust-cache-save");

test("macOS Clippy runs in its own CI job beside the native tests", () => {
  assert.ok(clippy, "Clippy needs its own job");
  assert.equal(clippy.if, "inputs.mode == 'ci'");
  assert.equal(clippy.needs, undefined);
  assert.equal(clippy["runs-on"], "blacksmith-12vcpu-macos-27");
  assert.equal(clippy["continue-on-error"], undefined);
  for (const [id, job] of Object.entries(jobs)) assert.ok(![job.needs].flat().includes("clippy"), id + " waits for Clippy");
});

test("the split keeps every check and gives each one to a single job", () => {
  for (const command of CHECKS) {
    const owners = Object.entries(jobs).filter(([, job]) => commands(job).includes(command));
    assert.deepEqual(owners.map(([id]) => id), ["clippy"], command);
    const step = clippy.steps.find(({ run }) => run?.split("\n").includes(command));
    assert.equal(step.if, undefined, command);
    assert.equal(step["continue-on-error"], undefined, command);
  }
  assert.deepEqual(commands(clippy).filter((command) => CHECKS.includes(command)), CHECKS);
  assert.doesNotMatch(JSON.stringify(clippy.steps), /test-runner\.py (?!prune-test-programs )/);
});

test("the macOS build job keeps the native tests, the goldens and the AppKit handoff", () => {
  const native = build.steps.find((step) => step.name === "Native tests");
  assert.equal(native.if, "inputs.mode == 'ci'");
  assert.equal(native.env.ARDIA_GOLDENS, "check");
  assert.match(native.run, /^crates=\$\(cargo metadata .*\)\npython3 -I scripts\/ci\/test-runner\.py macos .* --focused-only --visual$/);
  const goldens = build.steps.find((step) => step.with?.name === "ui-goldens-macos");
  assert.equal(goldens.if, "failure() && inputs.mode == 'ci'");
  assert.equal(goldens.with.path, native.env.ARDIA_GOLDENS_OUT);
  const appkit = build.steps.find((step) => step.with?.name === "appkit-tests");
  assert.equal(appkit.if, "inputs.mode == 'ci' && inputs.mac_keyboard");
});

test("the macOS script tests start with the build, on their own shards, and nothing waits for them", () => {
  assert.equal(scripts.if, "inputs.mode == 'ci' && inputs.mac_scripts");
  assert.equal(scripts.needs, undefined);
  assert.equal(scripts["runs-on"], "blacksmith-6vcpu-macos-26");
  assert.equal(scripts["continue-on-error"], undefined);
  assert.deepEqual(scripts.strategy, { "fail-fast": false, matrix: { shard: [1, 2] } });
  for (const [id, job] of Object.entries(jobs)) assert.ok(![job.needs].flat().includes("scripts"), id + " waits for the script tests");
  for (const step of scripts.steps) {
    assert.equal(step.if, undefined);
    assert.equal(step["continue-on-error"], undefined);
  }
  assert.doesNotMatch(JSON.stringify(scripts.steps), /download-artifact|cargo|rust-env/);
  const { "fetch-depth": depth, filter } = scripts.steps.find(({ uses }) => uses?.startsWith("actions/checkout@")).with;
  const evaluate = (text, base_sha) => new Function("inputs", `return ${text.replace(/^\$\{\{|\}\}$/g, "")}`)({ base_sha });
  assert.deepEqual([evaluate(depth, ""), evaluate(filter, "")], ["2", ""], "a pull request reads its changed files from HEAD^1");
  assert.deepEqual([evaluate(depth, "a".repeat(40)), evaluate(filter, "a".repeat(40))], ["0", "blob:none"], "a push needs the last green commit");
  assert.equal(jobs.test.steps.find(({ uses }) => uses?.startsWith("actions/checkout@")).with["fetch-depth"], 2);
  assert.deepEqual(commands(scripts), ["pnpm install --frozen-lockfile", RUN_MAC]);
  assert.deepEqual(scripts.steps.find(({ run }) => run === RUN_MAC).env, {
    BASE_SHA: "${{ inputs.base_sha }}",
    FULL_CI: "${{ contains(github.event.pull_request.labels.*.name, 'full-ci') }}",
    SHARD: "${{ matrix.shard }}",
    SHARDS: "${{ strategy.job-total }}",
  });
  assert.deepEqual(Object.keys(jobs).filter((id) => commands(jobs[id]).includes(RUN_MAC)), ["scripts"]);
});

test("the unlocked Mac keeps the keyboard tests and the release smoke tests", () => {
  const steps = Object.fromEntries(jobs.test.steps.filter(({ name }) => name).map((step) => [step.name, step.if]));
  assert.deepEqual(steps, {
    "AppKit keyboard and activation regressions": "inputs.mode == 'ci' && inputs.mac_keyboard",
    "Smoke and verify the Sparkle signatures": "inputs.mode == 'release'",
  });
  assert.equal(jobs.test.if, "!cancelled() && needs.build.result == 'success' && ((inputs.mode == 'release' && needs.sign.result == 'success') || (inputs.mode == 'ci' && inputs.mac_keyboard))");
  assert.equal(jobs.test["runs-on"], "${{ matrix.cpu == 'x64' && 'blacksmith-6vcpu-macos-27' || 'macos-26' }}");
});

test("a macOS release never starts or waits for the Clippy job", () => {
  assert.deepEqual(Object.keys(jobs).sort(), ["build", "clippy", "scripts", "sign", "test", "ubo-seed", "ux"]);
  assert.equal(jobs["ubo-seed"].if, "inputs.mode == 'release'");
  assert.equal(build.needs, "ubo-seed");
  assert.equal(build.if, "!cancelled() && (inputs.mode == 'ci' || needs.ubo-seed.result == 'success')");
  assert.equal(jobs.sign.needs, "build");
  assert.deepEqual(jobs.test.needs, ["build", "sign"]);
  assert.equal(build.steps.find((step) => step.name === "Unsigned application").if, "inputs.mode == 'release'");
});

test("macOS Clippy and the native tests never save the same Cargo cache", () => {
  const native = rustEnv(build).with;
  const lint = rustEnv(clippy).with;
  assert.equal(lint.cache_prefix, native.cache_prefix + "-clippy");
  assert.equal(lint.fallback_cache_prefix, native.cache_prefix, "a missing Clippy cache starts from the build job's");
  assert.equal(lint.cache_window_hours, "1", "at most one main run an hour pays for the save");
  assert.equal(lint.components, native.components, "both jobs share one cached toolchain");
  assert.equal(lint.metal, "true", "gpui_platform compiles Metal shaders");
  assert.equal(lint.target, "aarch64-apple-darwin");
  for (const job of [build, clippy]) {
    const save = job.steps[saveIndex(job)];
    assert.equal(save.if, SAVE);
    for (const key of ["key_prefix", "lock", "save", "main_scope"]) assert.equal(save.with[key], "${{ steps.rust.outputs." + key + " }}");
  }
  const trim = clippy.steps[saveIndex(clippy) - 1];
  assert.equal(trim.if, SAVE + " && steps.rust.outputs.save == 'true'");
  assert.match(trim.run, /^rm -rf target\/release target\/release-macos$/m);
  assert.match(trim.run, /^python3 -I scripts\/ci\/test-runner\.py prune-test-programs --keep gpui_platform$/m);
});
