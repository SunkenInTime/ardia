import "../lib/scratch-git.mjs";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { test } from "node:test";
import { chooseShards } from "./select-root-tests.mjs";
import { jobs, readYaml, workflows } from "./workflows.mjs";

const platforms = ["macos", "linux", "windows"];
const { ci, release } = workflows;
const path = (file) => new URL("../../" + file, import.meta.url);
const normalize = (needs) => [needs ?? []].flat();

test("all workflow dependencies, local calls and pinned external actions resolve", () => {
  for (const [name, { jobs }] of Object.entries(workflows)) {
    const text = readFileSync(path(".github/workflows/" + name + ".yml"), "utf8");
    if (name === "agent-check") {
      assert.doesNotMatch(text, /^\s*#|\b(?:packages|apps\/(?:browser|iphone|cli)|\.agents\/skills)\//im, name);
    } else {
      assert.doesNotMatch(text.replaceAll("--exclude 'gpui*'", "").replaceAll("--gpui-windows-checks", ""), /^\s*#|\b(?:packages|apps\/(?:browser|iphone|cli)|\.agents\/skills|crates\/ardia-[\w-]+)\/|\bgpui\b/im, name);
    }
    for (const [id, job] of Object.entries(jobs)) {
      for (const need of normalize(job.needs)) assert.ok(jobs[need] && need !== id, name + "/" + id);
      for (const { uses } of [job, ...(job.steps ?? [])]) {
        if (!uses) continue;
        if (uses.startsWith("./.github/")) assert.ok(existsSync(path(uses.endsWith(".yml") ? uses : uses + "/action.yml")), uses);
        if (!uses.startsWith("./")) assert.match(uses, /@[a-f0-9]{40}$/);
      }
    }
  }
});

test("every desktop and mobile caller grants the permissions of every called job", () => {
  const levels = ["none", "read", "write"];
  for (const { name, id, job } of jobs) {
    if (!job.uses?.startsWith("./.github/workflows/")) continue;
    const called = workflows[job.uses.split("/").at(-1).replace(/\.yml$/, "")];
    const granted = job.permissions ?? workflows[name].permissions;
    for (const [target, child] of Object.entries(called.jobs)) {
      for (const [scope, needed] of Object.entries(child.permissions ?? called.permissions)) {
        assert.ok(levels.indexOf(granted[scope] ?? "none") >= levels.indexOf(needed), [name, id, target, scope, needed].join(" "));
      }
    }
  }
});

test("only Rust lanes format, and every lane uses the scoped lint runners", () => {
  const { steps } = readYaml("../actions/checks/action.yml").runs;
  const format = steps.find((step) => step.run === "GPUI_CHECKS_HERE=1 scripts/check.sh fmt");
  assert.equal(format.if, "inputs.rust == 'true'");
  for (const command of ["tools/checks/lint-patterns.sh --test", "node tools/checks/lint-render-reach.mjs"]) {
    assert.equal(steps.find((step) => step.run?.split("\n").includes(command)).if, undefined);
  }
  assert.doesNotMatch(JSON.stringify(steps), /ast-grep scan|cargo fmt --all/);
});

test("Windows engine checks run the shared launch and tab activation tests even when Linux is skipped", () => {
  const checks = readYaml("../actions/checks/action.yml").runs.steps.find((step) => step.name === "Repository checks");
  assert.equal(checks.if, undefined);
  assert.equal(checks.env.WINDOWS_INPUTS, "${{ inputs.windows }}");
  const windows = checks.run.match(/^if \[ "\$WINDOWS_INPUTS" = true \]; then\n([\s\S]*?)^fi$/m)[1];
  const modules = windows.match(/^ {2}launch \S+ bash -c 'cd engine\/linux\/tests && python3 -m unittest ([^']+)'$/m)[1].split(/\s+/);
  for (const name of ["test_launch_switches", "test_extension_tab_activation"]) assert.ok(modules.includes(name), name);
});

test("Land and the shepherd use the same documented UI approvers on the default branch", () => {
  const file = ".github/UI_APPROVERS.td";
  const logins = readFileSync(path(file), "utf8").trim().split(/\s+/);
  assert.deepEqual(logins, ["mantrakp04", "shivamhwp", "araeyn"]);
  for (const doc of ["AGENTS.md", ".agents/guides/landing.md", ".agents/guides/git-and-prs.md"]) {
    const text = readFileSync(path(doc), "utf8");
    assert.ok(text.includes(file), doc);
    for (const login of logins) assert.ok(text.includes("@" + login), doc);
  }
  const land = workflows["pr-gate"].jobs;
  const shepherd = workflows.maintenance.jobs.shepherd;
  for (const job of [land.evaluate, land.sweep, land.labels, shepherd]) {
    const checkout = job.steps.find((step) => step.uses?.startsWith("actions/checkout@")).with;
    assert.equal(checkout.ref, "${{ github.event.repository.default_branch }}");
    assert.ok(checkout["sparse-checkout"].split("\n").some((line) => line === ".github" || line === "/" + file));
  }
});

test("shared checks have the history needed to verify Windows engine pins", () => {
  for (const job of [ci.jobs.checks, ci.jobs["root-tests"]]) {
    const checkout = job.steps.find((step) => step.uses?.startsWith("actions/checkout@")).with;
    assert.equal(checkout["fetch-depth"], 0);
    assert.equal(checkout.filter, undefined, "the filtered root suite checkout could stall (#19220)");
    assert.equal(checkout["sparse-checkout"], undefined);
  }
});

test("CI splits the root and Linux Rust tests over runners without leaving any out", () => {
  const { checks, "root-tests": root, "rust-build": build, "rust-tests": shards, "rust-verify": verify, "rust-lint": lint } = ci.jobs;
  const action = readYaml("../actions/checks/action.yml");
  const step = (job, text) => job.steps.find(({ run }) => run?.includes(text));
  const inputs = checks.steps.find(({ uses }) => uses === "./.github/actions/checks").with;
  assert.deepEqual([inputs.root, inputs.rust], ["false", "false"]);
  assert.deepEqual([action.inputs.root.default, action.inputs.rust.default], ["true", "true"]);
  assert.equal(action.runs.steps.find(({ run }) => run === "pnpm run test:root").if, "inputs.root == 'true'");

  assert.equal(root.if, "needs.gate.outputs.run == 'true'");
  assert.deepEqual(root.strategy.matrix.shard, chooseShards({ full: true }));
  assert.deepEqual(step(root, "select-root-tests.mjs --run").env, { ARDIA_REQUIRE_CRASH_FIXTURES: "1", FULL_CI: "true", SHARD: "${{ matrix.shard }}", SHARDS: "${{ strategy.job-total }}" });
  const install = action.runs.steps.find(({ name }) => name === "Install dependencies").run;
  assert.equal(step(root, "pnpm install").run.trim(), install.trim());

  const count = shards.strategy.matrix.shard.length;
  assert.deepEqual(shards.strategy.matrix.shard, Array.from({ length: count }, (_, index) => index + 1));
  assert.equal(build.outputs.crates, "${{ steps.crates.outputs.names }}");
  assert.match(step(build, "cargo metadata").run, /\[\.packages\[\]\.name\]/);
  for (const [job, command, crates] of [[build, "test-runner.py linux-build ", build.outputs.crates], [shards, "test-runner.py linux ", "${{ needs.rust-build.outputs.crates }}"]]) {
    const { env, run } = step(job, command);
    assert.equal(env.CRATES, crates);
    assert.match(run, /--crates "\$CRATES" --harnesses --visual/);
  }
  const { env, run } = step(shards, "test-runner.py linux ");
  assert.equal(env.SHARD, "${{ matrix.shard }}/${{ strategy.job-total }}");
  assert.match(run, /^xvfb-run -n 200 /m, "the harnesses start their own displays from :99");
  assert.ok(step(verify, "test-runner.py verify-linux "));
  assert.deepEqual(verify.needs, ["gate", "rust-build", "rust-tests"]);
  for (const job of [root, shards]) assert.equal(job.strategy["fail-fast"], false);
  for (const job of [checks, root, build, shards, verify, lint]) {
    for (const { "continue-on-error": ignored } of [job, ...job.steps]) assert.equal(ignored, undefined);
  }

  const linting = step(lint, "cargo clippy");
  assert.equal(linting.if, undefined);
  assert.equal(lint.if, build.if, "pull requests and pushes both lint beside the build");
  assert.equal(lint.needs, "gate");
  for (const command of ["GPUI_CHECKS_HERE=1 scripts/check.sh fmt", "cargo clippy --locked --workspace --exclude 'gpui*' --no-deps --all-targets -- -D warnings", "scripts/ci/core-smoke.sh"]) {
    assert.ok(linting.run.split("\n").includes(command), command);
    assert.equal(step(build, command), undefined, "the test shards wait for the build job, so it never lints");
  }
  const cache = (job) => job.steps.find(({ uses }) => uses === "./.github/actions/rust-env").with;
  assert.equal(cache(lint).cache_prefix, cache(build).cache_prefix + "-lint", "each job saves its own cache");
  assert.equal(cache(lint).fallback_cache_prefix, cache(build).cache_prefix);
  for (const job of [build, lint]) {
    const save = job.steps.at(-1);
    assert.equal(save.uses, "./.github/actions/rust-cache-save");
    assert.equal(save.if, "github.event_name == 'push'");
  }
});

test("root tests require the crash-report fixtures and give them a loopback-only namespace on Blacksmith", () => {
  const job = ci.jobs["root-tests"];
  assert.match(job["runs-on"], /^blacksmith-\d+vcpu-ubuntu-2404$/);
  const step = job.steps.find((step) => step.run === "node scripts/ci/select-root-tests.mjs --run");
  const loopback = job.steps.find((step) => step.run === "sudo sysctl -w net.core.fb_tunnels_only_for_init_net=2");
  assert.ok(loopback && job.steps.indexOf(loopback) < job.steps.indexOf(step));
  assert.equal(loopback.if, undefined);
  assert.equal(step.env.ARDIA_REQUIRE_CRASH_FIXTURES, "1");
  const file = "scripts/build/linux/crash-report-test.test.mjs";
  const result = spawnSync(process.execPath, ["--test", "--test-name-pattern=with a made-up app", file], {
    env: { ...step.env, PATH: "" },
    encoding: "utf8",
  });
  assert.equal(result.status, 1);
  assert.match(result.stdout + result.stderr, /loopback-only network namespace/);
});

test("Linux and Windows build versioned release hosts and consume the prepared blocker", () => {
  for (const os of ["linux", "windows"]) {
    const { env, jobs } = workflows["_os-" + os];
    assert.equal(env.VERSION, "${{ inputs.version }}");
    assert.equal(release.jobs[os].with.version, "${{ inputs.version }}");
    const host = jobs.build.steps.find((step) => /linux-build app-lib|cargo build.*-p app-host/.test(step.run));
    assert.ok(host.run.split(/linux-build app-lib|cargo build/)[0].includes('export ARDIA_RELEASE_VERSION="$VERSION"'));
    for (const { steps } of Object.values(jobs)) {
      for (const [index, step] of steps.entries()) {
        if (step.run?.includes("fetch-engine.ps1")) assert.equal(step.env.GH_TOKEN, "${{ github.token }}");
        if (!step.run?.includes("seed.mjs --check") && !step.run?.includes("windows-script.ps1 assemble")) continue;
        const before = steps.slice(0, index);
        assert.ok(before.some((step) => step.id === "ubo" && step.uses === "./.github/actions/ubo"));
        assert.equal(step.env.UBO, "${{ steps.ubo.outputs.ext_dir }}");
        if (os === "windows") assert.ok(step.run.includes("-UboDir $env:UBO"));
        else assert.ok(before.some((step) => step.uses === "./.github/actions/ubo-seed"));
      }
    }
  }
  assert.ok(workflows["_os-linux"].jobs.package.steps.some((step) => step.run?.includes('seed.mjs --check --blocker "$UBO"')));
});

test("mobile and Arch jobs reference checked-in release inputs", () => {
  const ios = workflows._mobile.jobs.ios.steps.find((step) => step.uses === "./.github/actions/rust-env");
  assert.equal(ios.with.target, "aarch64-apple-ios-sim");
  const android = "apps/android/scripts/androidRelease.ts";
  assert.ok(existsSync(path(android)) && JSON.stringify(workflows["release-mobile"]).includes(android));
  const arch = release.jobs.publish.steps.find((step) => step.run?.includes("/linux/arch/build-package.sh"));
  const key = "scripts/linux/linux-update.pem";
  assert.ok(existsSync(path(key)) && arch.run.includes('$PWD/' + key + ':/' + key + ':ro'));
});

test("main keeps one running push and the newest pending push while PRs cancel by ref", () => {
  const evaluate = (value, github) => typeof value === "boolean" ? value :
    new Function("github", "return " + (value.match(/\$\{\{(.+)\}\}/)?.[1] ?? value))(github);
  const queue = (github) => [evaluate(ci.concurrency.group, github), evaluate(ci.concurrency["cancel-in-progress"], github)];
  assert.equal(ci.concurrency.queue, undefined);
  const main = "refs/heads/main";
  for (const run_id of [1, 2, 3]) {
    assert.deepEqual(queue({ event_name: "push", ref: main, event: {}, run_id }), [main, false]);
    for (const draft of [false, true]) {
      for (const action of ci.on.pull_request.types) {
        for (const name of action === "labeled" ? ["full-ci", "land", "hold"] : [""]) {
          const ref = "refs/pull/9/merge";
          const event = { action, label: { name }, pull_request: { draft } };
          const github = { event_name: "pull_request", ref, event, run_id };
          assert.deepEqual(queue(github), [evaluate(ci.jobs.gate.if, github) ? ref : run_id, true], action + " " + name);
        }
      }
    }
  }
});

test("only pushes give the planner a token and all push selectors share its base", () => {
  const { gate, checks, macos } = ci.jobs;
  const step = (id) => gate.steps.find((step) => step.id === id);
  assert.equal(gate.permissions.actions, "read");
  assert.equal(ci.permissions.actions, undefined);
  assert.equal(step("plan").env.GH_TOKEN, "${{ github.event_name == 'push' && github.token || '' }}");
  assert.equal(gate.outputs.base_sha, "${{ steps.plan.outputs.base_sha }}");
  for (const id of ["mac-keyboard", "mac-scripts"]) assert.equal(step(id).env.BASE_SHA, gate.outputs.base_sha);
  assert.equal(checks.steps.find((step) => step.uses === "./.github/actions/checks").env.BASE_SHA, "${{ needs.gate.outputs.base_sha }}");
  const pins = readFileSync(path("engine/windows/prebuilt_test.py"), "utf8");
  assert.match(pins, /rollback_problem\(build.REPO, .*pushed_from\(\)/);
  assert.equal(macos.with.base_sha, "${{ needs.gate.outputs.base_sha }}");
  const { steps } = workflows["_os-macos"].jobs.scripts;
  assert.equal(steps.find((step) => step.run?.includes("--run-mac")).env.BASE_SHA, "${{ inputs.base_sha }}");
});

test("one path classifier controls all CI lanes", () => {
  assert.deepEqual(Object.keys(ci.on), ["pull_request", "push"]);
  assert.deepEqual(ci.on.push.branches, ["main"]);
  assert.equal(ci.jobs.gate.steps.filter((step) => step.id === "plan").length, 1);
  for (const lane of [...platforms, "mobile", "web", "cli"]) {
    assert.ok(ci.jobs[lane].if.includes("needs.gate.outputs." + lane + " == 'true'"));
    assert.ok(ci.jobs.gate.outputs[lane].includes("steps.plan.outputs." + lane));
  }
  assert.deepEqual(ci.jobs.web.strategy.matrix.app, ["site", "docs", "dashboard", "bot", "vault"]);
});

for (const os of platforms) {
  test(os + " uses the same build and test graph in CI and release", () => {
    const file = "_os-" + os;
    const { jobs, on } = workflows[file];
    assert.deepEqual(Object.keys(on), ["workflow_call"]);
    for (const [caller, mode] of [[ci, "ci"], [release, "release"]]) {
      assert.equal(caller.jobs[os].uses, "./.github/workflows/" + file + ".yml");
      assert.equal(caller.jobs[os].with.mode, mode);
    }
    assert.equal(release.jobs[os].needs, "generalized-tests");
    if (os === "macos") {
      assert.equal(jobs.sign.needs, "build");
      const pack = jobs.build.steps.find((step) => step.name === "Unsigned application");
      assert.ok(pack.run.includes('COPYFILE_DISABLE=1 tar --no-mac-metadata -cf "$RUNNER_TEMP/archive.tar" -C "$DIST" Ardia.xcarchive provenance.txt'));
      const unpackIndex = jobs.sign.steps.findIndex((step) => step.run?.includes("scripts/release/unpack-build.py"));
      const setupIndex = jobs.sign.steps.findIndex((step) => step.run?.includes("scripts/release/signing.sh setup"));
      assert.ok(unpackIndex >= 0 && setupIndex > unpackIndex);
      assert.doesNotMatch(JSON.stringify(jobs.sign.steps[unpackIndex]), /secrets\./);
    } else {
      assert.equal(jobs.package.needs, "build");
      assert.doesNotMatch(JSON.stringify(jobs.package), /secrets\./);
      assert.equal(jobs.sign.needs, "package");
      assert.doesNotMatch(JSON.stringify(jobs.sign), /ubo-seed|fetch-engine/);
    }
    assert.match(jobs.sign.if, /inputs.mode == 'release' && github.event_name == 'workflow_dispatch' && github.ref == 'refs\/heads\/main'/);
    assert.deepEqual(jobs.test.needs, ["build", "sign"]);
    if (os === "macos") {
      assert.ok(jobs.test.if.includes("(inputs.mode == 'release' && needs.sign.result == 'success') || (inputs.mode == 'ci' && inputs.mac_keyboard)"));
    } else {
      assert.ok(jobs.test.if.includes("inputs.mode == 'ci' || needs.sign.result == 'success'"));
    }
    assert.doesNotMatch(JSON.stringify(jobs.build), /secrets\./);
    for (const cpu of ["x64", "arm64"]) assert.ok(jobs.build.strategy.matrix.cpu.includes(cpu));
  });
}

test("release gates only permit an explicit performance skip after all platform tests succeed", () => {
  assert.deepEqual(Object.keys(release.on), ["workflow_dispatch"]);
  const { inputs } = release.on.workflow_dispatch;
  assert.equal(inputs.dry_run.default, true);
  assert.equal(inputs.skip_perf.default, false);
  const { publish, "perf-gate": perf } = release.jobs;
  assert.deepEqual(perf.needs, ["generalized-tests", "macos"]);
  assert.deepEqual(publish.needs, ["generalized-tests", ...platforms, "perf-gate"]);
  assert.equal(inputs.from_run.default, "");
  assert.ok(publish.if.includes("needs.generalized-tests.result == 'success'"));
  assert.ok(publish.if.includes("inputs.from_run != '' && !inputs.dry_run && needs.generalized-tests.outputs.tag_sha != ''"));
  for (const os of platforms) assert.ok(publish.if.includes("needs." + os + ".result == 'success'"));
  assert.match(publish.if, /needs.perf-gate.result == 'success' \|\| \(inputs.skip_perf && needs.perf-gate.result == 'skipped'\)/);
  for (const step of publish.steps.filter((step) => step.run?.includes("git push origin"))) assert.match(step.if, /!inputs.dry_run/);
  const assets = [...publish.steps.find((step) => step.name === "Download the platform artifacts").run.matchAll(/^start ([\w-]+) /gm)].map((match) => match[1]);
  assert.deepEqual(assets.sort(), ["linux-arm64", "linux-x64", "macos-arm64", "macos-x64", "windows"]);
});

const PERF_GATE_CALL = /scripts\/perf\/desktop\/(?:"?\$gate"?|quick|stable)-gate(?:\.sh|-previous\.mjs)\b/;
const GH_WRAPPER = /(?:(?:limit|timeout)\s+(?:(?:-[ks]|--kill-after|--signal)\s+\S+\s+|-\S+\s+)*\d+[smhd]?\s+|env\s+(?:(?:-u\s+\S+|-\S+|[A-Za-z_]\w*=\S*)\s+)*|(?:command|exec)\s+|[A-Za-z_]\w*=\S*\s+)*/;
const GH_API_CALL = new RegExp(`(?:^|[\\n;&|({]\\s*|&&\\s*|\\|\\|\\s*|=\\s*)${GH_WRAPPER.source}gh\\s+(?:api|release|run|pr|workflow|auth)\\b`);

function unauthenticatedApiSteps(entries) {
  const missing = [];
  for (const [name, workflow] of entries) {
    for (const [jobId, job] of Object.entries(workflow.jobs ?? {})) {
      const permissions = job.permissions ?? workflow.permissions ?? {};
      for (const step of job.steps ?? []) {
        const run = step.run ?? "";
        const perfGate = PERF_GATE_CALL.test(run);
        if (!perfGate && !GH_API_CALL.test(run)) continue;
        const env = { ...workflow.env, ...job.env, ...step.env };
        const token = env.GH_TOKEN ?? env.GITHUB_TOKEN ?? "";
        if (!token) missing.push(`${name}/${jobId}/${step.id ?? step.name ?? "step"}: missing GH_TOKEN`);
        if (perfGate && permissions.contents !== "read" && permissions.contents !== "write") {
          missing.push(`${name}/${jobId}/${step.id ?? step.name ?? "step"}: missing contents permission`);
        }
      }
    }
  }
  return missing;
}

test("perf-gate and every workflow step querying GitHub passes a token and keeps release read permission", () => {
  const sample = (stepEnv, permissions, run = 'scripts/perf/desktop/"$gate"-gate.sh candidate.zip --out out') => unauthenticatedApiSteps([[
    "sample",
    {
      permissions,
      jobs: {
        gate: {
          steps: [{ id: "perf", env: stepEnv, run }],
        },
      },
    },
  ]]);
  assert.deepEqual(sample({}, { contents: "read" }), ["sample/gate/perf: missing GH_TOKEN"]);
  assert.deepEqual(sample({ GH_TOKEN: "${{ github.token }}" }, {}), ["sample/gate/perf: missing contents permission"]);
  assert.deepEqual(sample({ GH_TOKEN: "${{ github.token }}" }, { contents: "read" }), []);
  for (const wrapped of [
    'fetch() { limit 600 gh run download 1 -R "$GITHUB_REPOSITORY" -n a; }',
    "timeout -k 10 300 gh api repos/o/r/releases",
    "env FOO=1 gh release view v1",
  ]) {
    assert.deepEqual(sample({}, {}, wrapped), ["sample/gate/perf: missing GH_TOKEN"], wrapped);
    assert.deepEqual(sample({ GH_TOKEN: "${{ github.token }}" }, {}, wrapped), [], wrapped);
  }

  const perf = release.jobs["perf-gate"];
  assert.equal(perf.permissions?.contents, "read");
  const step = perf.steps.find((entry) => entry.id === "perf");
  assert.ok(step?.run?.includes('scripts/perf/desktop/"$gate"-gate.sh'));
  assert.equal(step.env?.GH_TOKEN, "${{ github.token }}");
  assert.deepEqual(unauthenticatedApiSteps(Object.entries(workflows)), []);
});

test("a single workspace lock determines the Cargo cache on each runner", () => {
  const setup = jobs.flatMap(({ job }) => job.steps ?? []).filter((step) => step.uses === "./.github/actions/rust-env");
  assert.ok(setup.length >= 7);
  for (const { with: inputs } of setup) {
    assert.equal(inputs.lock_hash, "${{ hashFiles('Cargo.lock') }}");
    assert.ok(inputs.cache_prefix.startsWith("workspace-${{ runner.os }}-${{ runner.arch }}"));
    assert.doesNotMatch(inputs.components ?? "", /,/);
  }
  const check = readYaml("../actions/checks/action.yml");
  const rust = check.runs.steps.find((step) => step.run?.includes("cargo test"));
  assert.match(rust.run, /--workspace/);
  assert.equal(rust.env.ARDIA_REQUIRE_IMPORT_CROSSCHECK, "rust");
});

test("each Windows build saves its own Cargo cache without compressing it twice", () => {
  const { build: { steps }, check } = workflows["_os-windows"].jobs;
  const restore = steps.find((step) => step.uses === "./.github/actions/rust-env");
  assert.ok(restore.with.cache_prefix.endsWith("-${{ matrix.cpu }}"), "x64 and arm64 share a runner type, so one key would keep only the first save");
  const saves = steps.findIndex((step) => step.uses === "./.github/actions/rust-cache-save");
  const wrapper = steps[saves - 1];
  assert.equal(wrapper.if, steps[saves].if + " && steps.rust.outputs.save == 'true'");
  assert.ok(wrapper.run.includes('echo "$GITHUB_WORKSPACE/.github/actions/rust-cache-save/windows" >> "$GITHUB_PATH"'));
  assert.ok(existsSync(path(".github/actions/rust-cache-save/windows/zstd")));
  const tests = check.steps.find((step) => step.name === "Native tests");
  assert.equal(tests.env.CARGO_INCREMENTAL, "1");
  assert.ok(tests.run.indexOf("mv target/windows-incremental target/debug/incremental") < tests.run.indexOf("test-runner.py windows"));
  assert.ok(tests.run.includes("mv target/windows-incremental target/debug/incremental"));
});

test("the daily AppKit check saves its own Cargo cache after both tests pass", () => {
  const { build } = workflows["_os-macos"].jobs;
  const rustEnv = (step) => step.uses === "./.github/actions/rust-env";
  const daily = workflows.maintenance.jobs["warm-appkit-cache"];
  assert.ok(daily, "main runs both AppKit tests every day, even when no keyboard file changes");
  assert.equal(daily["runs-on"], "macos-26");
  const { steps } = daily;
  const restore = steps.find(rustEnv);
  const keyboard = steps.find((step) => step.env?.ARDIA_REQUIRE_KEYBOARD === "1");
  const save = steps.find((step) => step.uses === "./.github/actions/rust-cache-save");
  assert.ok(steps.indexOf(restore) < steps.indexOf(keyboard) && steps.indexOf(keyboard) < steps.indexOf(save));
  assert.match(keyboard.run, /scripts\/ci\/desktop\.sh keyboard\s+cargo test --locked -p engine --test appkit_main_thread/);
  assert.notEqual(restore.with.cache_prefix, build.steps.find(rustEnv).with.cache_prefix);
  assert.equal(save.if, "github.ref == 'refs/heads/main' && !inputs.dry_run");
  assert.ok(restore.id);
  for (const key of ["key_prefix", "lock", "save", "main_scope"]) {
    assert.equal(save.with[key], "${{ steps." + restore.id + ".outputs." + key + " }}");
  }
});

test("desktop CI lints first-party crates without vendored GPUI, Linux runs the portable tests, and macOS and Windows run their native ones", () => {
  const clippyScope = "--locked --workspace --exclude 'gpui*'";
  for (const [name, steps] of [
    ["linux", readYaml("../actions/checks/action.yml").runs.steps],
    ["linux CI", ci.jobs["rust-lint"].steps],
    ["macos", ["clippy", "build"].flatMap((id) => workflows["_os-macos"].jobs[id].steps)],
    ["windows", ["clippy", "check"].flatMap((id) => workflows["_os-windows"].jobs[id].steps)],
  ]) {
    const commands = steps.flatMap((step) => step.run?.split("\n") ?? []);
    assert.ok(commands.includes(`cargo clippy ${clippyScope} --no-deps --all-targets -- -D warnings`), name);
    if (name === "macos") {
      assert.ok(commands.includes("cargo test --locked -p gpui_platform --no-run"), name);
      assert.ok(commands.some((command) => command.startsWith("python3 -I scripts/ci/test-runner.py macos ")), name);
      assert.ok(!commands.some((command) => /\bcargo test\b.*--workspace/.test(command)), "macOS runs the portable tests Linux already runs");
      const macTest = workflows["_os-macos"].jobs.test;
      assert.equal(macTest["runs-on"], "${{ matrix.cpu == 'x64' && 'blacksmith-6vcpu-macos-27' || 'macos-26' }}");
      assert.match(macTest.strategy.matrix.cpu, /\["arm64", "x64"\].*\|\| '\["arm64"\]'/);
      const keyboard = macTest.steps.find((step) => step.name === "AppKit keyboard and activation regressions");
      assert.equal(keyboard.env.ARDIA_REQUIRE_KEYBOARD, "1");
    } else if (name === "linux") {
      assert.ok(commands.some((command) => command.endsWith("cargo test --locked --workspace --exclude ui")), name);
      assert.ok(commands.some((command) => command.endsWith("cargo test --locked -p ui --lib --test integration --test scale")), name);
      assert.ok(commands.some((command) => command.includes("FONTCONFIG_FILE=") && command.endsWith("cargo test --locked -p ui --test shots")), name);
    } else if (name === "windows") {
      assert.ok(!commands.some((command) => command.includes("cargo test")), "Linux already runs the portable tests (#20068)");
      const [scope, tests] = ["Select Windows test crates", "Native tests"].map((name) => steps.find((step) => step.name === name));
      for (const step of [scope, tests]) assert.equal(step.if, undefined);
      assert.equal(scope.run, "python -I scripts/ci/plan.py --full");
      assert.equal(tests.env.CRATES, "${{ steps." + scope.id + ".outputs.windows_test_crates_csv }}");
      assert.equal(tests.env.UNIFY_CRATES, "${{ steps." + scope.id + ".outputs.windows_unify_crates_csv }}");
      assert.deepEqual(tests.run.split("\n").slice(-2), [
        'python -I scripts/ci/test-runner.py windows "$REPORT" --in-place --harnesses focused --gpui-windows-checks --crates "$CRATES" --unify-crates "$UNIFY_CRATES"',
        'python -I scripts/ci/test-runner.py verify-windows "$REPORT"',
      ]);
      const app = workflows["_os-windows"].jobs.build.steps.find((step) => step.name === "Build Windows application");
      assert.equal(app.if, undefined);
      assert.ok(app.run.includes('cargo build --locked --release -p app-host --target "$TARGET"'));
    }
  }
});

test("Blacksmith compiles both AppKit tests and the unlocked Mac runs those binaries", () => {
  const { build, test } = workflows["_os-macos"].jobs;
  assert.equal(build["runs-on"], "blacksmith-12vcpu-macos-27");
  const native = build.steps.find((step) => step.run === 'scripts/ci/desktop.sh keyboard-build "$RUNNER_TEMP/appkit-tests"');
  const upload = build.steps.find((step) => step.with?.name === "appkit-tests");
  const download = test.steps.find((step) => step.with?.name === "appkit-tests");
  assert.ok(build.steps.indexOf(upload) > build.steps.indexOf(native));
  assert.match(upload.uses, /^actions\/upload-artifact@/);
  assert.match(download.uses, /^actions\/download-artifact@/);
  for (const step of [native, upload, download]) assert.equal(step.if, "inputs.mode == 'ci' && inputs.mac_keyboard");
  assert.equal(upload.with["if-no-files-found"], "error");
  assert.equal(upload.with.path, download.with.path);
  assert.equal(download.with["run-id"], undefined);
  const run = test.steps.find((step) => step.run === "scripts/ci/desktop.sh keyboard");
  assert.ok(test.steps.indexOf(run) > test.steps.indexOf(download));
  assert.equal(run.if, "inputs.mode == 'ci' && inputs.mac_keyboard");
  assert.equal(run.env.APPKIT_TEST_DIR, download.with.path);
  assert.equal(run.env.ARDIA_REQUIRE_KEYBOARD, "1");
  assert.doesNotMatch(JSON.stringify(test.steps), /cargo test|rust-env/);
});

test("the AppKit handoff selects Cargo test executables and propagates harness failures", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "appkit tests-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const out = join(dir, "artifact");
  const env = { ...process.env, PATH: dir + ":" + process.env.PATH, APPKIT_TEST_DIR: out, ARDIA_REQUIRE_KEYBOARD: "1" };
  const run = (...args) => spawnSync("bash", ["scripts/ci/desktop.sh", ...args], { encoding: "utf8", env });
  const names = ["question_keeps_keyboard", "appkit_main_thread"];
  const targets = names.map((name) => {
    const executable = join(dir, name + "-hash");
    writeFileSync(executable, '#!/bin/bash\necho "${0##*/}:$ARDIA_REQUIRE_KEYBOARD"\n', { mode: 0o644 });
    return { reason: "compiler-artifact", target: { name, kind: ["test"] }, executable };
  });
  writeFileSync(join(dir, "cargo"), '#!/bin/bash\ncat "$APPKIT_TEST_DIR.json"\n', { mode: 0o755 });
  const stage = (records) => {
    writeFileSync(out + ".json", records.map((record) => JSON.stringify(record)).join("\n"));
    return run("keyboard-build", out);
  };
  assert.notEqual(stage(targets.slice(0, 1)).status, 0);
  assert.notEqual(stage([...targets, { ...targets[0], executable: targets[1].executable }]).status, 0);
  const build = stage([...targets, { reason: "build-finished", success: true }]);
  assert.equal(build.status, 0, build.stderr);
  const result = run("keyboard");
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(result.stdout.trim().split("\n"), names.map((name) => name + ":1"));
  for (const [index, name] of names.entries()) {
    writeFileSync(join(out, name), "#!/bin/bash\nexit 17\n");
    const failure = run("keyboard");
    assert.equal(failure.status, 17);
    assert.equal(failure.stdout, index === 0 ? "" : names[0] + ":1\n");
    assert.equal(stage(targets).status, 0);
  }
});

test("CLI packaging checks the distributed v3 manifest and shared folder table", (t) => {
  const step = readYaml("../actions/cli/action.yml").runs.steps.find((step) => step.name === "Validate packaged plugin manifest");
  const dir = mkdtempSync(join(tmpdir(), "cli-manifest-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const target = join(dir, "archives/cli/plugin.json");
  mkdirSync(dirname(target), { recursive: true });
  const manifest = JSON.parse(readFileSync(path("plugins/cli/plugin.json"), "utf8"));
  for (const change of [{}, { manifest: 2 }, { id: "other" }, { version: "0.invalid" }]) {
    writeFileSync(target, JSON.stringify({ ...manifest, ...change }));
    const run = spawnSync("bash", ["-ec", step.run], { cwd: path(""), encoding: "utf8", env: { ...process.env, RUNNER_TEMP: dir } });
    assert.equal(run.status === 0, Object.keys(change).length === 0, run.stderr);
  }
  assert.ok(step.run.includes("diff -u crates/app/src/plugins/folders/shared_table.json plugins/cli/ts/assets/config-folders.json"));
});

test("seed generations continue sequentially and a resume cannot wipe its own tree", () => {
  const { jobs } = workflows["engine-seed"];
  for (const [kind, count] of [["tree", 3], ["mac", 4]]) {
    for (let n = 1; n <= count; n++) {
      const job = jobs[kind + "-" + n];
      assert.ok(normalize(job.needs).includes("plan"));
      if (n > 1) assert.ok(job.needs.includes(kind + "-" + (n - 1)));
      assert.equal(job.steps.at(-1).uses, "./.github/actions/engine-seed-" + kind);
    }
  }
  const wipe = readYaml("../actions/engine-seed-tree/action.yml").runs.steps.find((step) => step.run?.includes("sudo find"));
  assert.equal(wipe.if, "inputs.fresh == 'true' && inputs.first == 'true'");
});

test("CLI packaging validates every platform and never publishes a dry run", () => {
  const cli = workflows["release-plugins"];
  assert.deepEqual(cli.on.push.tags, ["cli-v*"]);
  assert.equal(cli.on.workflow_dispatch.inputs.dry_run.default, true);
  assert.deepEqual(
    [cli.jobs["build-macos"]["runs-on"], ...cli.jobs.build.strategy.matrix.include.map(({ runner }) => runner)],
    [...new Set(ci.jobs.cli.strategy.matrix.include.map(({ runner }) => runner))],
  );
  assert.equal(cli.jobs["sign-macos"]["runs-on"], "macos-26");
  assert.equal(cli.jobs["package-macos"]["runs-on"], "macos-26");
  assert.deepEqual(cli.jobs.publish.needs, ["validate", "build", "build-windows", "package-macos"]);
  for (const need of ["build", "build-windows", "package-macos"]) assert.ok(cli.jobs.publish.if.includes(`needs.${need}.result == 'success'`), need);
  assert.match(cli.jobs.publish.steps.at(-1).if, /!inputs.dry_run/);
  assert.equal(workflows.maintenance.jobs["update-cua-driver"].if, "github.event.schedule == '0 13 * * *'");
});

test("the CLI release builds, checks and publishes Windows x64 and arm64 archives", (t) => {
  const { "build-windows": build, publish } = workflows["release-plugins"].jobs;
  assert.equal(build.needs, "validate");
  assert.deepEqual(build.strategy.matrix.include, [
    { platform: "windows-x64", runner: "windows-2025" },
    { platform: "windows-arm64", runner: "windows-11-arm" },
  ]);
  assert.equal(build["runs-on"], "${{ matrix.runner }}");
  assert.equal(build.defaults.run.shell, "bash");
  assert.equal(build.env.ARDIA_CLI_PLATFORM, "${{ matrix.platform }}");
  assert.doesNotMatch(JSON.stringify(build), /secrets\.|continue-on-error/);
  const at = (text) => build.steps.findIndex((step) => (step.run ?? step.uses).includes(text));
  assert.ok(at("plugins/cli/build.sh") > 0);
  assert.ok(at("scripts/release/cli-check-build.sh") > at("plugins/cli/build.sh"));
  assert.ok(at("actions/upload-artifact@") > at("scripts/release/cli-check-build.sh"));
  const upload = build.steps[at("actions/upload-artifact@")].with;
  assert.equal(upload.name, "cli-${{ matrix.platform }}");
  assert.equal(upload["if-no-files-found"], "error");
  assert.deepEqual(
    upload.path.trim().split("\n"),
    ["ardia-cli", "cli-plugin"].flatMap((name) => ["", ".sha256"].map((end) => "${{ runner.temp }}/out/" + name + "-${{ env.VERSION }}-${{ matrix.platform }}.tar.gz" + end)),
  );

  const download = publish.steps.find((step) => step.with?.pattern === "cli-windows-*");
  assert.equal(download.with["merge-multiple"], true);
  assert.equal(download.with.path, "assets");
  const verify = publish.steps.findIndex((step) => step.name === "Verify checksums and prepare the installer");
  assert.ok(publish.steps.indexOf(download) < verify);
  assert.match(publish.steps.at(-1).run, /gh release create "cli-v\$VERSION" assets\/\*/);

  const dir = mkdtempSync(join(tmpdir(), "cli-publish-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  mkdirSync(join(dir, "plugins/cli"), { recursive: true });
  mkdirSync(join(dir, "bin"));
  writeFileSync(join(dir, "plugins/cli/install.sh"), "#!/bin/sh\nrepo=old\n");
  writeFileSync(join(dir, "bin/sha256sum"), '#!/bin/sh\nexec shasum -a 256 "$@"\n', { mode: 0o755 });
  const names = ["macos-arm64", "linux-x64", "linux-arm64", "windows-x64", "windows-arm64"]
    .flatMap((platform) => ["cli-plugin", "ardia-cli"].map((name) => `${name}-1.2.3-${platform}.tar.gz`));
  const run = (change = () => {}) => {
    rmSync(join(dir, "assets"), { recursive: true, force: true });
    mkdirSync(join(dir, "assets"));
    for (const name of names) {
      writeFileSync(join(dir, "assets", name), name);
      writeFileSync(join(dir, "assets", name + ".sha256"), `${createHash("sha256").update(name).digest("hex")}  ${name}\n`);
    }
    change();
    return spawnSync("bash", ["-ec", publish.steps[verify].run], {
      cwd: dir, encoding: "utf8", env: { ...process.env, PATH: `${join(dir, "bin")}:${process.env.PATH}`, VERSION: "1.2.3", GITHUB_REPOSITORY: "ardia-browser/ardia" },
    });
  };
  const good = run();
  assert.equal(good.status, 0, good.stderr);
  assert.match(readFileSync(join(dir, "assets/install.sh"), "utf8"), /^repo=ardia-browser\/ardia$/m);
  for (const name of names) {
    assert.notEqual(run(() => writeFileSync(join(dir, "assets", name), "changed")).status, 0, `${name} was changed`);
    assert.notEqual(run(() => rmSync(join(dir, "assets", name + ".sha256"))).status, 0, `${name} has no checksum`);
  }
});

test("cargo-deny checks every crate for advisories on dependency changes and once a day", () => {
  const uses = "./.github/actions/cargo-deny";
  const { steps } = readYaml("../actions/cargo-deny/action.yml").runs;
  const [install, advisories, ...rest] = steps;
  assert.match(install.env.DENY_SHA256, /^[a-f0-9]{64}$/);
  assert.match(install.run, /--retry 5 --retry-all-errors --max-time 60/);
  assert.match(install.run, /sha256sum --check --strict/);
  assert.equal(advisories.if, undefined);
  assert.match(advisories.run, /^cargo deny --locked --workspace --all-features --config \.config\/deny\.toml check advisories$/);
  for (const step of rest) assert.equal(step.if, "inputs.advisories-only != 'true'");
  for (const check of ["sources", "bans licenses"]) assert.ok(rest.some(({ run }) => run.includes("check " + check)), check);
  for (const step of steps) {
    assert.equal(step["continue-on-error"], undefined);
    assert.doesNotMatch(step.run, /\|\| true/);
  }
  assert.ok(existsSync(path(".config/deny.toml")));

  const { deny } = ci.jobs;
  assert.equal(deny.if, "needs.gate.outputs.run == 'true' && needs.gate.outputs.deny == 'true'");
  assert.equal(ci.jobs.gate.outputs.deny, "${{ steps.plan.outputs.deny }}");
  assert.deepEqual(deny.steps.at(-1), { uses });

  const daily = workflows.maintenance.jobs.advisories;
  for (const job of [deny, daily]) assert.equal(job["continue-on-error"], undefined);
  assert.deepEqual(daily.steps.at(-1), { uses, with: { "advisories-only": "true" } });
  const crons = workflows.maintenance.on.schedule.map(({ cron }) => cron).filter((cron) => daily.if.includes(cron));
  assert.equal(crons.length, 1);
  assert.match(crons[0], /^\d+ \d+ \* \* \*$/);
  assert.ok(workflows.maintenance.on.workflow_dispatch.inputs.task.options.includes("advisories"));
});

test("release ubo-seed publishes a directory only after a successful nonempty engine fetch", (t) => {
  const job = workflows["_os-linux"].jobs.package;
  const step = job.steps.find((s) => s.id === "engine");
  const dir = mkdtempSync(join(tmpdir(), "ubo-fetch-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const fetch = join(dir, "engine/scripts/fetch-engine.sh");
  mkdirSync(dirname(fetch), { recursive: true });
  writeFileSync(fetch, '#!/bin/bash\n[[ "$*" == "--arch linux-x86_64" ]] || exit 2\necho "$RESULT"\nexit "$STATUS"\n', { mode: 0o755 });
  const output = join(dir, "output");
  for (const [status, result] of [[42, "/partial"], [0, ""], [0, "/engine path"]]) {
    writeFileSync(output, "");
    const run = spawnSync("bash", ["-ec", step.run], {
      cwd: dir, encoding: "utf8", env: { ...process.env, ENGINE_ARCH: "linux-x86_64", GITHUB_OUTPUT: output, STATUS: String(status), RESULT: result },
    });
    const ok = status === 0 && result !== "";
    assert.equal(run.status === 0, ok, `fetch returned ${status} and '${result}': ${run.stderr}`);
    assert.equal(readFileSync(output, "utf8"), ok ? `dir=${result}\n` : "");
  }
});

test("release packaging checks out all engine inputs", () => {
  for (const job of [workflows["_os-linux"].jobs.package, workflows["_os-macos"].jobs.sign, workflows["_os-windows"].jobs.package]) {
    const checkout = job.steps.find((step) => step.uses?.startsWith("actions/checkout@"));
    assert.ok(checkout);
    assert.equal(checkout.with?.["sparse-checkout"], undefined);
  }
});

test("Windows verifies signatures in CI and checks the release installer hash before all seven shards", () => {
  const { check, test, signpath } = workflows["_os-windows"].jobs;
  for (const job of [check, signpath]) assert.ok(job.steps.some((step) => step.run === "scripts/build/windows/verify-authenticode.test.ps1"));
  assert.deepEqual(JSON.parse(test.strategy.matrix.shard.match(/'([^']*?,[^']*)'/)[1]), ["1,6,7", "2", "5", "3,4"]);
  assert.equal(test.env.CHECK_SHARD, "${{ matrix.shard }}");
  const run = test.steps.map((step) => step.run).join("\n");
  assert.match(run, /Get-FileHash .* -Algorithm SHA256[\s\S]*-cne .*throw[\s\S]*installer-check\.ps1 .* -Shard \(\$env:CHECK_SHARD -split ","\)/);
});

test("old and new agent clients dispatch the same command and find its run by commit and nonce", () => {
  const agent = workflows["agent-check"];
  const inputs = agent.on.workflow_dispatch.inputs;
  assert.deepEqual(Object.keys(inputs), ["sha", "nonce", "command", "artifact", "runner", "downloads"]);
  assert.deepEqual(Object.keys(inputs).filter((name) => inputs[name].required), ["sha", "nonce", "command"]);
  assert.equal(agent["run-name"], "agent-check ${{ inputs.sha }} ${{ inputs.nonce }}: ${{ inputs.command }}");
  assert.equal(agent.jobs.run.name, "Command");
  assert.equal(agent.jobs.cleanup.needs, "run");
  assert.equal(agent.jobs.cleanup.if, "always()");
});
