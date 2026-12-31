import assert from "node:assert/strict";
import { test } from "node:test";
import { read } from "../../../scripts/lib/gpui-source.mjs";

const REQUIRED_SMOKE_RUNTIME_PACKAGES = [
  "xvfb", "xauth", "x11-utils",
  "libvulkan1", "mesa-vulkan-drivers", "libegl1", "libgl1", "libgl1-mesa-dri",
  "bubblewrap", "gnome-keyring", "dbus-x11", "desktop-file-utils", "gdb",
  "libx11-6", "libx11-xcb1", "libxcb1", "libxcb-xinput0", "libxcb-xkb1",
  "libxcomposite1", "libxcursor1", "libxdamage1", "libxext6", "libxfixes3",
  "libxi6", "libxinerama1", "libxrandr2", "libxtst6", "libxkbcommon0", "libxkbcommon-x11-0",
  "libwayland-client0", "libwayland-cursor0", "libwayland-egl1",
  "libfontconfig1", "libfreetype6", "libnss3", "libnspr4",
  "libatk1.0-0t64", "libatk-bridge2.0-0t64", "libatspi2.0-0t64", "libcups2t64", "libdbus-1-3",
  "libgbm1", "libdrm2", "libexpat1", "libcairo2", "libpango-1.0-0", "libudev1",
  "libasound2t64", "libglib2.0-0t64", "libgtk-3-0t64", "libsecret-1-0",
];

const CI_ONLY_TOOLS = new Set(["strace", "gcc"]);

function parseTestJobSteps(workflowText) {
  const testJob = workflowText.split(/^(?=  [\w-]+:$)/m).find((section) => section.startsWith("  test:\n"));
  assert.ok(testJob, "_os-linux.yml must define a test job");
  const stepsSection = testJob.split("\n    steps:\n")[1];
  assert.ok(stepsSection, "test job must define steps");
  return stepsSection.split(/\n      - /).map((raw, index) => {
    const text = index === 0 ? raw.replace(/^      - /, "") : raw;
    const name = text.match(/^name:\s*(.+)$/m)?.[1]?.trim() ?? `step-${index}`;
    const condition = text.match(/^\s*if:\s*(.+)$/m)?.[1]?.trim() ?? "";
    const runMatch = text.match(/^\s*run:\s*(?:\|-?\n([\s\S]*)|([^\n]+))$/m);
    const run = runMatch ? (runMatch[1] ?? runMatch[2] ?? "") : "";
    return { name, condition, run };
  });
}

function aptPackages(script, beforeIndex = script.length) {
  const slice = script.slice(0, beforeIndex).replace(/\\\n/g, " ");
  const packages = new Set();
  for (const match of slice.matchAll(/(?:^|\n|&&|\|\||[;&|])[ \t]*(?:[A-Z_][A-Z0-9_]*=\S*[ \t]+)*scripts\/build\/linux\/apt-install\.sh[ \t]+([^\n;&|]+)/g)) {
    for (const token of match[1].trim().split(/\s+/)) {
      if (token && !token.startsWith("-")) packages.add(token);
    }
  }
  return packages;
}

function unquoted(text) {
  if ((text.startsWith("\"") && text.endsWith("\"")) || (text.startsWith("'") && text.endsWith("'"))) {
    return text.slice(1, -1);
  }
  return text;
}

function scopeOf(condition) {
  const clean = unquoted(condition.trim()).replace(/^\$\{\{\s*|\s*\}\}$/g, "").trim();
  if (!clean) return { modes: new Set(["ci", "release"]), cpus: new Set(["x64", "arm64"]) };
  if (/\|\|/.test(clean)) {
    return { branches: clean.split("||").map((part) => scopeOf(part)) };
  }
  const modes = new Set();
  const cpus = new Set(["x64", "arm64"]);
  const hasCi = /inputs\.mode\s*==\s*'ci'/.test(clean);
  const hasRelease = /inputs\.mode\s*==\s*'release'/.test(clean);
  if (hasCi) modes.add("ci");
  if (hasRelease) modes.add("release");
  if (!hasCi && !hasRelease) {
    modes.add("ci");
    modes.add("release");
  }
  const cpuMatch = clean.match(/matrix\.cpu\s*==\s*'(x64|arm64)'/);
  if (cpuMatch) {
    cpus.clear();
    cpus.add(cpuMatch[1]);
  }
  return { modes, cpus };
}

function scopePairs(scope) {
  if (scope.branches) {
    const seen = new Map();
    for (const branch of scope.branches) {
      for (const pair of scopePairs(branch)) seen.set(pair.join(":"), pair);
    }
    return [...seen.values()];
  }
  const pairs = [];
  for (const mode of scope.modes) {
    for (const cpu of scope.cpus) pairs.push([mode, cpu]);
  }
  return pairs;
}

function scopeMatches(scope, mode, cpu) {
  if (scope.branches) return scope.branches.some((branch) => scopeMatches(branch, mode, cpu));
  return scope.modes.has(mode) && scope.cpus.has(cpu);
}

function covers(installerCondition, consumerCondition) {
  const installer = scopeOf(installerCondition);
  return scopePairs(scopeOf(consumerCondition)).every(([mode, cpu]) => scopeMatches(installer, mode, cpu));
}

function smokeRuntimeProblems(workflowText) {
  const steps = parseTestJobSteps(workflowText);
  const smokeSteps = steps
    .map((step, index) => ({ step, index, smokeAt: step.run.search(/(?:scripts\/ci\/desktop\.sh\s+linux-smoke|scripts\/build\/linux\/smoke\.mjs)\b/) }))
    .filter(({ smokeAt }) => smokeAt >= 0);
  const problems = [];
  const entries = [];
  for (const { step, index, smokeAt } of smokeSteps) {
    const installed = new Set(aptPackages(step.run, smokeAt));
    for (let earlier = 0; earlier < index; earlier += 1) {
      if (covers(steps[earlier].condition, step.condition)) {
        for (const pkg of aptPackages(steps[earlier].run)) installed.add(pkg);
      }
    }
    const missing = REQUIRED_SMOKE_RUNTIME_PACKAGES.filter((pkg) => !installed.has(pkg));
    if (missing.length) problems.push(`${step.name} (${step.condition || "always"}): missing ${missing.join(", ")}`);
    const pairs = scopePairs(scopeOf(step.condition));
    entries.push({ step, pairs, installed });
  }
  const ciEntries = entries.filter(({ pairs }) => pairs.some(([mode]) => mode === "ci"));
  const releaseEntries = entries.filter(({ pairs }) => pairs.some(([mode]) => mode === "release"));
  if (!ciEntries.length) problems.push("missing ci linux-smoke step");
  if (!releaseEntries.length) problems.push("missing release linux-smoke step");
  for (const ci of ciEntries) {
    const ciCpus = new Set(ci.pairs.filter(([mode]) => mode === "ci").map(([, cpu]) => cpu));
    for (const rel of releaseEntries) {
      const relCpus = new Set(rel.pairs.filter(([mode]) => mode === "release").map(([, cpu]) => cpu));
      const shared = [...ciCpus].filter((cpu) => relCpus.has(cpu));
      if (!shared.length) continue;
      const drift = [...ci.installed].filter((pkg) => !CI_ONLY_TOOLS.has(pkg) && !rel.installed.has(pkg)).sort();
      if (drift.length) problems.push(`release linux-smoke (${rel.step.name}) is missing runtime packages installed for ci (${ci.step.name}): ${drift.join(", ")}`);
    }
  }
  return problems;
}

test("every Linux smoke mode (ci and release, x64 and arm64) installs display and GPU runtime packages first (#19940)", () => {
  assert.deepEqual(smokeRuntimeProblems(read(".github/workflows/_os-linux.yml")), []);
});

test("the Linux smoke runtime check catches release-only omissions, cpu-narrow installs, echoed installs, wrong order, and drift", () => {
  assert.equal(covers("inputs.mode == 'ci'", "inputs.mode == 'release'"), false);
  assert.equal(covers("inputs.mode == 'release'", "inputs.mode == 'ci' && matrix.cpu == 'x64'"), false);
  assert.equal(covers("${{ inputs.mode == 'release' }}", "inputs.mode == 'release'"), true);
  assert.equal(covers("\"inputs.mode == 'release'\"", "inputs.mode == 'release'"), true);

  const allRuntime = REQUIRED_SMOKE_RUNTIME_PACKAGES.join(" ");
  const makeWorkflow = ({ releaseInstall = `      - name: Install runtime\n        if: inputs.mode == 'release'\n        run: scripts/build/linux/apt-install.sh ${allRuntime}\n`, ciPackages = `strace gcc ${allRuntime}`, releaseRun = "          scripts/ci/desktop.sh linux-smoke --package app.AppImage", extraSteps = "" } = {}) =>
    [
      "jobs:",
      "  test:",
      "    steps:",
      extraSteps.trimEnd(),
      "      - name: CI smoke",
      "        if: inputs.mode == 'ci' && matrix.cpu == 'x64'",
      "        run: |-",
      `          scripts/build/linux/apt-install.sh ${ciPackages}`,
      "          scripts/ci/desktop.sh linux-smoke --app app",
      releaseInstall.trimEnd(),
      "      - name: Release smoke",
      "        if: inputs.mode == 'release'",
      "        run: |-",
      releaseRun,
      "",
    ].filter(Boolean).join("\n");

  assert.deepEqual(smokeRuntimeProblems(makeWorkflow()), []);
  assert.deepEqual(
    smokeRuntimeProblems(makeWorkflow({
      releaseInstall: `      - name: Install runtime\n        if: \${{ inputs.mode == 'release' }}\n        run: scripts/build/linux/apt-install.sh ${allRuntime}\n`,
    })),
    [],
  );
  assert.match(smokeRuntimeProblems(makeWorkflow({ releaseInstall: "" })).join("\n"), /Release smoke.*missing xvfb.*mesa-vulkan-drivers/);
  assert.match(
    smokeRuntimeProblems(makeWorkflow({
      releaseInstall: `      - name: Install runtime\n        if: inputs.mode == 'release'\n        run: echo scripts/build/linux/apt-install.sh ${allRuntime}\n`,
    })).join("\n"),
    /Release smoke.*missing xvfb/,
  );
  assert.match(
    smokeRuntimeProblems(makeWorkflow({
      releaseInstall: `      - name: Install runtime\n        if: inputs.mode == 'release' && matrix.cpu == 'x64'\n        run: scripts/build/linux/apt-install.sh ${allRuntime}\n`,
    })).join("\n"),
    /Release smoke.*missing xvfb/,
  );
  assert.match(
    smokeRuntimeProblems(makeWorkflow({
      releaseInstall: "",
      releaseRun: `          scripts/ci/desktop.sh linux-smoke --package app.AppImage\n          scripts/build/linux/apt-install.sh ${allRuntime}`,
    })).join("\n"),
    /Release smoke.*missing xvfb/,
  );
  assert.match(
    smokeRuntimeProblems(makeWorkflow({
      releaseInstall: `      - name: Install runtime\n        if: inputs.mode == 'release'\n        run: scripts/build/linux/apt-install.sh ${REQUIRED_SMOKE_RUNTIME_PACKAGES.filter((p) => p !== "mesa-vulkan-drivers" && p !== "libxtst6").join(" ")}\n`,
    })).join("\n"),
    /missing mesa-vulkan-drivers, libxtst6/,
  );
  assert.match(
    smokeRuntimeProblems(makeWorkflow({ ciPackages: `strace gcc libextra-runtime0 ${allRuntime}` })).join("\n"),
    /missing runtime packages installed for ci \(CI smoke\): libextra-runtime0/,
  );
  assert.match(
    smokeRuntimeProblems(makeWorkflow({
      extraSteps: [
        "      - name: CI arm64 smoke",
        "        if: inputs.mode == 'ci' && matrix.cpu == 'arm64'",
        "        run: |-",
        `          scripts/build/linux/apt-install.sh strace gcc libextra-runtime0 ${allRuntime}`,
        "          scripts/ci/desktop.sh linux-smoke --app app",
      ].join("\n"),
    })).join("\n"),
    /missing runtime packages installed for ci \(CI arm64 smoke\): libextra-runtime0/,
  );
  assert.match(
    smokeRuntimeProblems([
      "jobs:",
      "  test:",
      "    steps:",
      "      - name: Release-only runtime",
      "        if: inputs.mode == 'release'",
      `        run: scripts/build/linux/apt-install.sh ${allRuntime}`,
      "      - name: CI smoke",
      "        if: inputs.mode == 'ci' && matrix.cpu == 'x64'",
      "        run: |-",
      "          scripts/ci/desktop.sh linux-smoke --app app",
      "      - name: Release smoke",
      "        if: inputs.mode == 'release'",
      "        run: |-",
      "          scripts/ci/desktop.sh linux-smoke --package app.AppImage",
      "",
    ].join("\n")).join("\n"),
    /CI smoke.*missing xvfb/,
  );
});
