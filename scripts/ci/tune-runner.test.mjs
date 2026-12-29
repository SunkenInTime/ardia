import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";
import { STUCK } from "../lib/stuck.mjs";

const YAML = requirePackage("yaml");

const REPO = fileURLToPath(new URL("../../", import.meta.url));
const SCRIPT = join(REPO, "scripts/ci/tune-runner.sh");

function parseEnvFile(text) {
  const entries = {};
  for (const line of text.split(/\r?\n/)) {
    if (!line) continue;
    const eq = line.indexOf("=");
    assert.notEqual(eq, -1, `invalid GITHUB_ENV line: ${line}`);
    entries[line.slice(0, eq)] = line.slice(eq + 1);
  }
  return entries;
}

function runWithMocks(mocks, extraEnv = {}) {
  const dir = mkdtempSync(join(tmpdir(), "tune-runner-test-"));
  const binDir = join(dir, "bin");
  const envFile = join(dir, "github-env");
  const logFile = join(dir, "calls.log");
  try {
    mkdirSync(binDir, { recursive: true });
    writeFileSync(envFile, "");
    writeFileSync(logFile, "");
    for (const [name, body] of Object.entries(mocks)) {
      const target = join(binDir, name);
      writeFileSync(target, `#!/usr/bin/env bash\n${body}\n`);
      chmodSync(target, 0o755);
    }
    const result = spawnSync("bash", [SCRIPT], {
      encoding: "utf8",
      env: {
        PATH: `${binDir}:${process.env.PATH ?? "/usr/bin:/bin:/usr/sbin:/sbin"}`,
        HOME: dir,
        GITHUB_ENV: envFile,
        CALLS_LOG: logFile,
        ...extraEnv,
      },
    });
    return {
      result,
      exported: parseEnvFile(readFileSync(envFile, "utf8")),
      calls: readFileSync(logFile, "utf8").trim().split("\n").filter(Boolean),
    };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

test("tune-runner.sh prints help and rejects unknown flags", () => {
  const help = spawnSync("bash", [SCRIPT, "-h"], { encoding: "utf8" });
  assert.equal(help.status, 0, help.stderr);
  assert.match(help.stdout, /nodiscard/);
  assert.match(help.stdout, /--eatmydata/);
  const bad = spawnSync("bash", [SCRIPT, "--unknown"], { encoding: "utf8" });
  assert.equal(bad.status, 64);
});

test("tune-runner.sh enables nodiscard, sysctl writeback and cache tuning, parallel git checkout, and opt-in eatmydata", () => {
  const text = readFileSync(SCRIPT, "utf8");
  assert.match(text, /mount -o remount,nodiscard \//);
  assert.match(text, /vm\.dirty_background_ratio=50/);
  assert.match(text, /vm\.dirty_ratio=80/);
  assert.match(text, /vm\.swappiness=1/);
  assert.match(text, /vm\.vfs_cache_pressure=10/);
  assert.match(text, /checkout\.workers 0/);
  assert.match(text, /LD_PRELOAD=/);
  assert.match(text, /if \[ "\$eatmydata" != true \]/);
});

test("tune-runner.sh exports CPU saturation env vars on macOS and never writes blocked NODE_OPTIONS", () => {
  const makeMocks = (cpus) => ({
    uname: 'echo "Darwin"',
    git: 'echo "git $*" >> "$CALLS_LOG"',
    sudo: 'echo "sudo $*" >> "$CALLS_LOG"',
    sysctl: `echo "sysctl $*" >> "$CALLS_LOG"; echo "${cpus}"`,
  });

  const big = runWithMocks(makeMocks(16));
  assert.equal(big.result.status, 0, big.result.stderr);
  assert.deepEqual(big.calls.filter((line) => line.startsWith("sysctl")), ["sysctl -n hw.ncpu"]);
  assert.deepEqual(big.exported, {
    CARGO_HTTP_MULTIPLEXING: "true",
    CARGO_BUILD_PIPELINING: "true",
    ZSTD_NBTHREADS: "0",
    XZ_OPT: "-T0",
    MAKEFLAGS: "-j16",
    CMAKE_BUILD_PARALLEL_LEVEL: "16",
    RAYON_NUM_THREADS: "16",
  });
  assert.equal("NODE_OPTIONS" in big.exported, false);

  const medium = runWithMocks(makeMocks(4));
  assert.equal(medium.result.status, 0, medium.result.stderr);
  assert.equal(medium.exported.MAKEFLAGS, "-j4");
  assert.equal("NODE_OPTIONS" in medium.exported, false);
});

test("tune-runner.sh never overrides env vars explicitly set by the caller", () => {
  const run = runWithMocks(
    {
      uname: 'echo "Darwin"',
      git: 'echo "git $*" >> "$CALLS_LOG"',
      sudo: 'echo "sudo $*" >> "$CALLS_LOG"',
      sysctl: 'case "$2" in hw.ncpu) echo "8" ;; hw.memsize) echo "17179869184" ;; esac',
    },
    {
      CARGO_HTTP_MULTIPLEXING: "false",
      XZ_OPT: "-T2",
      MAKEFLAGS: "-j2",
      CMAKE_BUILD_PARALLEL_LEVEL: "2",
      RAYON_NUM_THREADS: "2",
      NODE_OPTIONS: "--max-old-space-size=2048",
    },
  );
  assert.equal(run.result.status, 0, run.result.stderr);
  assert.deepEqual(run.exported, {
    CARGO_BUILD_PIPELINING: "true",
    ZSTD_NBTHREADS: "0",
  });
});

test("tune-runner.sh applies Linux mount and VM sysctls and exports Linux CPU env vars", () => {
  const run = runWithMocks({
    uname: 'echo "Linux"',
    nproc: 'echo "12"',
    free: 'printf "              total        used        free\\nMem:          16384        1000       15384\\n"',
    git: 'echo "git $*" >> "$CALLS_LOG"',
    sudo: 'shift; echo "priv $*" >> "$CALLS_LOG"',
    mount: 'echo "priv mount $*" >> "$CALLS_LOG"',
    sysctl: 'echo "priv sysctl $*" >> "$CALLS_LOG"',
  });
  assert.equal(run.result.status, 0, run.result.stderr);
  assert.equal(run.exported.MAKEFLAGS, "-j12");
  assert.equal(run.exported.CMAKE_BUILD_PARALLEL_LEVEL, "12");
  assert.equal(run.exported.RAYON_NUM_THREADS, "12");
  assert.ok(run.calls.some((line) => line.includes("mount -o remount,nodiscard /")), run.calls.join("\n"));
  assert.ok(
    run.calls.some(
      (line) =>
        line.includes("sysctl -q -w") &&
        line.includes("vm.swappiness=1") &&
        line.includes("vm.vfs_cache_pressure=10"),
    ),
    run.calls.join("\n"),
  );
});

test("Windows uses the runner CPU count and checkout settings without hardware probes", () => {
  const probe = 'echo "${0##*/}" >> "$CALLS_LOG"';
  const mocks = {
    uname: 'echo "MINGW64_NT-10.0"',
    nproc: probe + "; echo 4",
    wmic: probe,
    pwsh: probe,
    powershell: probe,
    "powershell.exe": probe,
    git: probe,
    sudo: probe,
    mount: probe,
    sysctl: probe,
  };
  const run = runWithMocks(mocks, {
    NUMBER_OF_PROCESSORS: "8",
    GIT_CONFIG_COUNT: "6",
    GIT_CONFIG_KEY_5: "checkout.workers",
    GIT_CONFIG_VALUE_5: "0",
  });
  assert.equal(run.result.status, 0, run.result.stderr);
  assert.deepEqual(run.calls, []);
  assert.doesNotMatch(run.result.stdout, /ram_mb/);
  assert.equal(run.exported.MAKEFLAGS, "-j8");
  assert.equal(run.exported.CMAKE_BUILD_PARALLEL_LEVEL, "8");
  assert.equal(run.exported.RAYON_NUM_THREADS, "8");
  for (const value of ["", "0", "bad"]) {
    const fallback = runWithMocks(mocks, { NUMBER_OF_PROCESSORS: value });
    assert.equal(fallback.result.status, 0, fallback.result.stderr);
    assert.equal(fallback.exported.MAKEFLAGS, "-j4");
    assert.deepEqual(fallback.calls, ["git", "nproc"]);
  }
});

test("tune-runner composite action resolves the script from github.workspace so subdirectory jobs work", () => {
  const action = readFileSync(join(REPO, ".github/actions/tune-runner/action.yml"), "utf8");
  assert.match(action, /working-directory: \$\{\{ github\.workspace \}\}/);
  assert.match(action, /"\$GITHUB_WORKSPACE\/scripts\/ci\/tune-runner\.sh"/);
});

test("Linux setup joins apt after Node setup and propagates package failures before sandbox and workspace steps", (t) => {
  const { steps } = YAML.parse(readFileSync(join(REPO, ".github/actions/linux-setup/action.yml"), "utf8")).runs;
  const start = steps.findIndex((step) => step.id === "packages");
  const wait = steps.findIndex((step) => step.name === "Wait for Ubuntu packages");
  const overlap = steps.slice(start + 1, wait);
  assert.deepEqual(overlap.map((step) => step.uses.split("@")[0]), ["pnpm/action-setup", "actions/setup-node"]);
  assert.ok(overlap.every((step) => step.if === "inputs.install_node == 'true'"));
  assert.ok(wait < steps.findIndex((step) => step.name === "Sandbox"));
  assert.ok(wait < steps.findIndex((step) => step.name === "Workspace"));
  assert.equal(steps[start].env.ARDIA_APT_EATMYDATA, "1");
  assert.match(steps[start].env.ARDIA_APT_CACHE_READ_ONLY, /steps\.apt-cache\.outputs\.cache-hit == 'true' \|\| github\.event_name == 'pull_request'/);
  const dir = mkdtempSync(join(tmpdir(), "linux-setup-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  mkdirSync(join(dir, "scripts/build/linux"), { recursive: true });
  writeFileSync(join(dir, "scripts/build/linux/apt-install.sh"), '#!/bin/bash\necho "$@"\nexit "$APT_RC"\n', { mode: 0o755 });
  for (const installNode of ["true", "false"]) {
    for (const rc of [0, 42]) {
      const output = join(dir, "output");
      writeFileSync(output, "");
      const env = { ...process.env, RUNNER_TEMP: dir, GITHUB_OUTPUT: output, PACKAGES: "clang curl", INSTALL_NODE: installNode, APT_RC: String(rc) };
      const run = (script) => spawnSync("bash", ["-c", script], { cwd: dir, env, encoding: "utf8", timeout: STUCK });
      let result = run(steps[start].run);
      if (installNode === "true") {
        assert.equal(result.status, 0, result.stderr);
        env.DIR = readFileSync(output, "utf8").trim().slice("dir=".length);
        result = run(steps[wait].run);
      }
      assert.equal(result.status, rc, result.stderr);
      assert.equal(result.stdout.trim(), "clang curl");
    }
  }
});

test("desktop build and release jobs keep eatmydata outside the application", () => {
  for (const os of ["linux", "macos", "windows"]) {
    const workflow = YAML.parse(readFileSync(join(REPO, ".github/workflows/_os-" + os + ".yml"), "utf8"));
    assert.doesNotMatch(JSON.stringify(workflow.jobs), /LD_PRELOAD|eatmydata/);
  }
});
