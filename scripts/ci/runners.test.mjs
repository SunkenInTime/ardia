import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";

const YAML = requirePackage("yaml");

const REPO = fileURLToPath(new URL("../../", import.meta.url));
const WORKFLOWS = join(REPO, ".github/workflows");
const GITHUB_FREE = new Set(["ubuntu-latest", "ubuntu-24.04", "ubuntu-24.04-arm", "macos-26", "macos-15", "windows-latest", "windows-11-arm"]);
const GITHUB_MAC_JOBS = {
  "agent-check.yml": ["run"],
  "engine-pgo.yml": ["train"],
  "ios-release.yml": ["upload"],
  "mac-keyboard.yml": ["test"],
  "macos-scripts.yml": ["test"],
  "release.yml": ["macos-tests", "sign-package", "appcast-deltas", "gpui-invariants", "gpui-smoke", "gpui-smoke-rn", "gpui-update-smoke", "intel-sign-package", "intel-appcast-deltas"],
};
const BLACKSMITH_ALLOWED = {
  "agent-check.yml": { run: ["blacksmith-8vcpu-ubuntu-2404", "blacksmith-8vcpu-windows-2025", "blacksmith-6vcpu-macos-27"] },
  "deploy.yml": { docs: "blacksmith-8vcpu-ubuntu-2404", dashboard: "blacksmith-8vcpu-ubuntu-2404" },
  "deploy-site.yml": { build: "blacksmith-8vcpu-ubuntu-2404" },
  "kani.yml": { prove: "blacksmith-4vcpu-ubuntu-2404" },
  "linux-engine-fixtures.yml": { checks: "blacksmith-4vcpu-ubuntu-2404" },
  "perf-gate.yml": { test: "blacksmith-6vcpu-macos-27" },
  "rust.yml": {
    "core-linux": "blacksmith-4vcpu-ubuntu-2404",
    "core-linux-exports": "blacksmith-4vcpu-ubuntu-2404",
    "core-linux-boringssl": "blacksmith-4vcpu-ubuntu-2404",
    "core-macos": "blacksmith-6vcpu-macos-27",
    "linux-update-helper": "blacksmith-4vcpu-ubuntu-2404",
  },
  "android-release.yml": { release: "blacksmith-16vcpu-ubuntu-2404" },
  "engine-android.yml": { chromium: "blacksmith-32vcpu-ubuntu-2404" },
  "engine-ci.yml": {
    "pr-tree": "blacksmith-32vcpu-ubuntu-2404",
    "pr-mac": "blacksmith-12vcpu-macos-27",
    keepalive: "blacksmith-2vcpu-ubuntu-2404",
    "main-tree": "blacksmith-32vcpu-ubuntu-2404",
    "main-mac": "blacksmith-12vcpu-macos-27",
  },
  "engine-pgo.yml": { build: ["blacksmith-32vcpu-ubuntu-2404", "blacksmith-12vcpu-macos-27"] },
  "engine-seed-mac.yml": { chunk: "blacksmith-12vcpu-macos-27" },
  "engine-series-base.yml": { "pack-linux": "blacksmith-32vcpu-ubuntu-2404", "pack-mac": "blacksmith-12vcpu-macos-27" },
  "engine-seed-tree.yml": { chunk: "blacksmith-32vcpu-ubuntu-2404" },
  "gpui.yml": {
    lint: "blacksmith-4vcpu-ubuntu-2404",
    linux: "blacksmith-16vcpu-ubuntu-2404",
    "linux-test": "blacksmith-4vcpu-ubuntu-2404",
    macos: "blacksmith-12vcpu-macos-27",
    "macos-lint": "blacksmith-6vcpu-macos-27",
    bundle: "blacksmith-6vcpu-macos-27",
    "windows-lint": "blacksmith-4vcpu-ubuntu-2404",
    "windows-build": "blacksmith-16vcpu-windows-2025",
  },
  "mobile-core.yml": {
    rust: "blacksmith-4vcpu-ubuntu-2404",
    android: "blacksmith-16vcpu-ubuntu-2404",
    "android-engine": "blacksmith-4vcpu-ubuntu-2404",
    xcframework: "blacksmith-12vcpu-macos-27",
    "ardia-ui": "blacksmith-6vcpu-macos-27",
  },
  "ios-release.yml": { release: "blacksmith-6vcpu-macos-27" },
  "linux.yml": {
    "gpui-x64": ["blacksmith-16vcpu-ubuntu-2404", "blacksmith-8vcpu-ubuntu-2404"],
    "gpui-arm64": "blacksmith-16vcpu-ubuntu-2404-arm",
    "gpui-verify": "blacksmith-4vcpu-ubuntu-2404",
    "gpui-verify-arm64": "blacksmith-8vcpu-ubuntu-2404-arm",
    "gpui-install": "blacksmith-4vcpu-ubuntu-2404",
  },
  "windows.yml": { "gpui-x64-build": "blacksmith-16vcpu-windows-2025", "gpui-arm64-build": "blacksmith-16vcpu-windows-2025" },
  "release.yml": {
    build: "blacksmith-12vcpu-macos-27",
    "intel-build": "blacksmith-12vcpu-macos-27",
    "intel-launch": "blacksmith-6vcpu-macos-27",
    "macos-tests": "blacksmith-6vcpu-macos-27",
  },
};

function workflows() {
  return readdirSync(WORKFLOWS)
    .filter((name) => name.endsWith(".yml"))
    .map((name) => ({ name, doc: YAML.parse(readFileSync(join(WORKFLOWS, name), "utf8")) }));
}

function expressionLabels(value) {
  const text = String(value).trim();
  if (!text.startsWith("${{")) return [text];
  const body = text.replace(/^\$\{\{/, "").replace(/\}\}$/, "");
  if (/[()]/.test(body)) return [text];
  const results = body.split("||").map((choice) => choice.split("&&").pop().trim());
  return results.every((result) => /^'[^']+'$/.test(result)) ? results.map((result) => result.slice(1, -1)) : [text];
}

function matrixLabels(job) {
  const matrix = (job.strategy && job.strategy.matrix) || {};
  const listed = Array.isArray(matrix.runner) ? matrix.runner : [];
  const included = Array.isArray(matrix.include) ? matrix.include.map((entry) => entry && entry.runner).filter(Boolean) : [];
  return [...listed, ...included].map(String);
}

function runnerLabels(job) {
  const runsOn = job["runs-on"];
  if (runsOn === undefined) return [];
  if (Array.isArray(runsOn)) return runsOn.map(String);
  if (typeof runsOn === "object") return [JSON.stringify(runsOn)];
  if (String(runsOn).trim() === "${{ matrix.runner }}") {
    const labels = matrixLabels(job);
    return labels.length ? labels : [String(runsOn)];
  }
  return expressionLabels(runsOn);
}

function jobsOf(doc) {
  return Object.entries((doc && doc.jobs) || {});
}

function allowedLabels(allowed, name, id) {
  const entry = allowed[name] && allowed[name][id];
  if (!entry) return [];
  return Array.isArray(entry) ? entry : [entry];
}

function policyProblems(entries, allowed = BLACKSMITH_ALLOWED) {
  const problems = [];
  for (const { name, doc } of entries) {
    for (const [id, job] of jobsOf(doc)) {
      for (const label of runnerLabels(job)) {
        if (GITHUB_FREE.has(label) || allowedLabels(allowed, name, id).includes(label)) continue;
        problems.push(`${name} job ${id} runs on ${label}: move it to a free GitHub runner (${[...GITHUB_FREE].join(", ")}), or add it to BLACKSMITH_ALLOWED with the reason in the commit and .agents/guides/ci-runners.md`);
      }
    }
  }
  return problems;
}

test("every job runs on a free GitHub runner unless it is on the Blacksmith allowlist", () => {
  const entries = workflows();
  assert.deepEqual(policyProblems(entries), []);
  const seen = new Set(entries.flatMap(({ doc }) => jobsOf(doc).flatMap(([, job]) => runnerLabels(job))));
  for (const label of ["ubuntu-24.04", "macos-26", "windows-latest", "windows-11-arm"]) assert.ok(seen.has(label), `the scan finds ${label}`);
});

test("the policy flags paid, self-hosted, unpinned and unreadable runners and allows only the exact allowlisted label", () => {
  const job = (runsOn, extra = {}) => ({ "runs-on": runsOn, steps: [], ...extra });
  const doc = {
    jobs: {
      free: job("ubuntu-latest"),
      mac: job("macos-26"),
      reusable: { uses: "./.github/workflows/linux.yml" },
      heavy: job("blacksmith-32vcpu-ubuntu-2404"),
      bigger: job("blacksmith-16vcpu-ubuntu-2404"),
      paid: job("blacksmith-2vcpu-ubuntu-2404"),
      hosted: job("self-hosted"),
      labels: job(["self-hosted", "ubuntu-latest"]),
      group: job({ group: "large" }),
      latest: job("macos-latest"),
      input: job("${{ inputs.runner }}"),
      fallback: job("${{ inputs.runner || 'ubuntu-24.04' }}"),
      picked: job("${{ inputs.big && 'blacksmith-8vcpu-ubuntu-2404' || 'ubuntu-latest' }}"),
      matrix: job("${{ matrix.runner }}", { strategy: { matrix: { include: [{ runner: "ubuntu-latest" }, { runner: "blacksmith-4vcpu-ubuntu-2404" }] } } }),
    },
  };
  const flagged = new Set(policyProblems([{ name: "x.yml", doc }], { "x.yml": { heavy: "blacksmith-32vcpu-ubuntu-2404", bigger: "blacksmith-32vcpu-ubuntu-2404" } }).map((problem) => problem.split(" ")[2]));
  assert.deepEqual([...flagged].sort(), ["bigger", "fallback", "group", "hosted", "input", "labels", "latest", "matrix", "paid", "picked"]);
  assert.equal(policyProblems([{ name: "y.yml", doc: { jobs: { heavy: job("blacksmith-32vcpu-ubuntu-2404") } } }], { "x.yml": { heavy: "blacksmith-32vcpu-ubuntu-2404" } }).length, 1);
});

const VOUCH_GATE_RUNNER = "ubuntu-24.04";

test("every vouch gate runs on GitHub's free runner, so an unvouched fork PR starts no paid job", () => {
  const gates = workflows().flatMap(({ name, doc }) => jobsOf(doc).filter(([, job]) => JSON.stringify(job.steps || []).includes("vouch.gate(")).map(([id, job]) => ({ name, id, job })));
  assert.ok(gates.length >= 12, `the scan finds every vouch gate (found ${gates.length})`);
  for (const { name, id, job } of gates) assert.deepEqual(runnerLabels(job), [VOUCH_GATE_RUNNER], `${name} job ${id} is a vouch gate and runs on ${VOUCH_GATE_RUNNER}`);
});

test("every Blacksmith allowlist entry names a job that still runs on that label", () => {
  const byName = new Map(workflows().map(({ name, doc }) => [name, doc]));
  for (const [name, jobs] of Object.entries(BLACKSMITH_ALLOWED)) {
    assert.ok(byName.has(name), `${name} is allowlisted but no longer exists`);
    const doc = byName.get(name);
    for (const [id, entry] of Object.entries(jobs)) {
      const labels = Array.isArray(entry) ? entry : [entry];
      const job = doc.jobs && doc.jobs[id];
      assert.ok(job, `${name} job ${id} is allowlisted but no longer exists`);
      for (const label of labels) {
        assert.ok(/^blacksmith-/.test(label), `${name} job ${id} is allowlisted for ${label}, which isn't a Blacksmith label`);
        assert.ok(runnerLabels(job).includes(label), `${name} job ${id} is allowlisted for ${label} but runs on ${runnerLabels(job).join(", ")}: drop its entry`);
      }
    }
  }
});

test("only versioned Linux x64 packages use 16 vCPUs", () => {
  const { jobs } = YAML.parse(readFileSync(join(WORKFLOWS, "linux.yml"), "utf8"));
  const runner = jobs["gpui-x64"]["runs-on"];
  assert.doesNotMatch(runner, /outputs.full/);
  assert.ok(runner.includes("inputs.version != '' && 'blacksmith-16vcpu-ubuntu-2404'"));
});

test("only release, signing, pinned and Mac script test jobs use GitHub's Macs, because the org gets five at a time", () => {
  const found = {};
  for (const { name, doc } of workflows()) {
    const jobs = jobsOf(doc).filter(([, job]) => runnerLabels(job).some((label) => label.includes("macos-") && !label.startsWith("blacksmith-"))).map(([id]) => id);
    if (jobs.length) found[name] = jobs;
  }
  assert.deepEqual(found, GITHUB_MAC_JOBS);
});

test("Mac release signing and packaging stay on free GitHub macOS runners", () => {
  const { jobs } = YAML.parse(readFileSync(join(WORKFLOWS, "release.yml"), "utf8"));
  for (const id of ["build", "intel-build"]) {
    assert.deepEqual(runnerLabels(jobs[id]), ["blacksmith-12vcpu-macos-27"]);
    assert.equal(jobs[id].env.ARDIA_DEFER_SIGNING, "1");
  }
  for (const id of ["sign-package", "intel-sign-package", "appcast-deltas", "intel-appcast-deltas"]) assert.deepEqual(runnerLabels(jobs[id]), ["macos-26"]);
});

test("SignPath builds and signs exclusively on GitHub-hosted Windows runners", () => {
  const doc = YAML.parse(readFileSync(join(WORKFLOWS, "windows-signpath.yml"), "utf8"));
  assert.deepEqual(Object.keys(doc.on), ["workflow_dispatch"]);
  assert.equal(doc.on.workflow_dispatch.inputs.signing_policy.default, "test-signing");
  assert.equal(doc.on.workflow_dispatch.inputs.cpu.default, "x64");
  for (const [id, job] of jobsOf(doc)) {
    assert.deepEqual(runnerLabels(job).sort(), ["windows-11-arm", "windows-latest"], id);
    for (const step of job.steps) {
      if (step.uses && !step.uses.startsWith("./")) assert.match(step.uses, /@[a-f0-9]{40}$/);
      if (step.uses?.startsWith("actions/checkout@")) assert.equal(step.with["persist-credentials"], false);
    }
  }
  const { steps } = doc.jobs.sign;
  const requests = steps.filter((step) => step.uses?.startsWith("signpath/github-action-submit-signing-request@"));
  assert.deepEqual(requests.map((step) => step.with["artifact-configuration-slug"]), ["windows-binaries", "windows-installer"]);
  assert.equal(JSON.stringify(doc).match(/SIGNPATH_API_TOKEN/g)?.length, 2);
  for (const request of requests) {
    assert.equal(request.with["api-token"], "${{ secrets.SIGNPATH_API_TOKEN }}");
    assert.equal(request.with["signing-policy-slug"], "${{ inputs.signing_policy }}");
    assert.equal(request.with["wait-for-completion"], true);
    const upload = steps[steps.indexOf(request) - 1];
    assert.match(upload.uses, /^actions\/upload-artifact@/);
    assert.equal(request.with["github-artifact-id"], "${{ steps." + upload.id + ".outputs.artifact-id }}");
    assert.match(steps[steps.indexOf(request) + 1].run, /verify-authenticode\.ps1 .* -ExpectedSubject \$env:RELEASE_SUBJECT -ExpectedThumbprint \$env:RELEASE_THUMBPRINT/);
  }
});

test("SignPath preserves symbols matched to the signed app and update verifier", () => {
  const { jobs } = YAML.parse(readFileSync(join(WORKFLOWS, "windows-signpath.yml"), "utf8"));
  const { steps } = jobs.sign;
  const pack = steps.findIndex((step) => step.run?.includes("app-symbols.mjs pack"));
  assert.ok(pack > steps.findIndex((step) => step.id === "sign-binaries"));
  assert.match(steps[pack].run, /ArdiaApp\.dll.*ardia_app_host\.pdb.*ardia-update-verify\.exe.*ardia_update_verify\.pdb/);
  const upload = steps.find((step) => step.with?.name === "windows-signpath-symbols-${{ matrix.cpu }}");
  assert.ok(steps.indexOf(upload) > pack);
  assert.match(upload.uses, /^actions\/upload-artifact@/);
  assert.equal(upload.with["if-no-files-found"], "error");
  assert.equal(upload.with.path, "${{ runner.temp }}/${{ env.SYMBOLS }}");
  assert.ok(steps[pack].run.includes('"$env:RUNNER_TEMP/$env:SYMBOLS"'));
});

test("Windows PR checks run the Authenticode tests", () => {
  const { jobs } = YAML.parse(readFileSync(join(WORKFLOWS, "windows.yml"), "utf8"));
  const prep = jobs["gpui-x64"].steps.find((step) => step.id === "prep");
  assert.match(prep.run, /"scripts\/windows\/verify-authenticode\.test\.ps1"/);
});

test("a release job that reads a secret runs only on GitHub's runners", () => {
  const readers = [];
  for (const name of ["release.yml", "linux.yml", "windows.yml"]) {
    for (const [id, job] of jobsOf(YAML.parse(readFileSync(join(WORKFLOWS, name), "utf8")))) {
      if (job.uses || !/\bsecrets\b(?!\.GITHUB_TOKEN\b)/.test((JSON.stringify(job).match(/\$\{\{.*?\}\}/g) ?? []).join(" "))) continue;
      readers.push(id);
      for (const label of runnerLabels(job)) assert.ok(GITHUB_FREE.has(label), `${name} job ${id} reads a secret, so it can't run on ${label}`);
    }
  }
  for (const id of ["sign-package", "intel-sign-package", "appcast-deltas", "intel-appcast-deltas", "gpui-smoke", "gpui-smoke-rn", "gpui-update-smoke", "linux-sign", "linux-rpm-sign", "linux-arm64-sign", "windows-sign", "publish", "aur"]) {
    assert.ok(readers.includes(id), `${id} reads a secret`);
  }
});

test("only the release's signed carry-over tests take a GitHub Mac, because they refuse any other machine", () => {
  const { include } = YAML.parse(readFileSync(join(WORKFLOWS, "release.yml"), "utf8")).jobs["macos-tests"].strategy.matrix;
  assert.deepEqual(include.filter(({ runner }) => runner !== "blacksmith-6vcpu-macos-27"), [{ suite: "signed", runner: "macos-26" }]);
});

test("iOS release builds on 6-vCPU Blacksmith and offloads App Store Connect upload to free macos-26", () => {
  const { jobs } = YAML.parse(readFileSync(join(WORKFLOWS, "ios-release.yml"), "utf8"));
  assert.deepEqual(runnerLabels(jobs.release), ["blacksmith-6vcpu-macos-27"]);
  assert.deepEqual(runnerLabels(jobs.upload), ["macos-26"]);
  assert.deepEqual(allowedLabels(BLACKSMITH_ALLOWED, "ios-release.yml", "upload"), []);
  assert.deepEqual(runnerLabels(jobs["wait-upload"]), ["ubuntu-24.04"]);
});

test("the land gate and the bots never run on a paid runner", () => {
  const cheap = ["land.yml", "land-tables.yml", "vouch-check-pr.yml", "vouch-manage.yml", "stale.yml", "cla.yml", "pr-shepherd.yml", "caches.yml", "conventions.yml", "checks.yml"];
  for (const name of cheap) assert.equal(BLACKSMITH_ALLOWED[name], undefined, `${name} is allowlisted for Blacksmith`);
});

test("a runner chosen by an expression is read as each label it can pick", () => {
  const labels = (runsOn, extra = {}) => runnerLabels({ "runs-on": runsOn, ...extra });
  assert.deepEqual(labels("${{ inputs.runner == 'ubuntu' && 'ubuntu-latest' || 'macos-26' }}"), ["ubuntu-latest", "macos-26"]);
  assert.deepEqual(labels("${{ inputs.runner == 'mac' && 'macos-latest' || 'blacksmith-2vcpu-ubuntu-2404' }}"), ["macos-latest", "blacksmith-2vcpu-ubuntu-2404"]);
  assert.deepEqual(labels("${{ inputs.runner }}"), ["${{ inputs.runner }}"]);
  assert.deepEqual(labels("${{ inputs.runner || 'ubuntu-24.04' }}"), ["${{ inputs.runner || 'ubuntu-24.04' }}"]);
  assert.deepEqual(labels("${{ inputs.big && inputs.runner || 'ubuntu-24.04' }}"), ["${{ inputs.big && inputs.runner || 'ubuntu-24.04' }}"]);
  assert.deepEqual(labels("${{ (inputs.big && 'blacksmith-8vcpu-ubuntu-2404') || 'ubuntu-24.04' }}"), ["${{ (inputs.big && 'blacksmith-8vcpu-ubuntu-2404') || 'ubuntu-24.04' }}"]);
  assert.deepEqual(labels(["self-hosted", "linux"]), ["self-hosted", "linux"]);
  assert.deepEqual(labels({ group: "large" }), ['{"group":"large"}']);
  assert.deepEqual(labels("${{ matrix.runner }}", { strategy: { matrix: { runner: ["ubuntu-latest"], include: [{ runner: "blacksmith-4vcpu-ubuntu-2404" }] } } }), ["ubuntu-latest", "blacksmith-4vcpu-ubuntu-2404"]);
  assert.deepEqual(labels("${{ matrix.runner }}"), ["${{ matrix.runner }}"]);
  assert.deepEqual(runnerLabels({ uses: "./.github/workflows/linux.yml" }), []);
});

test("no workflow routes jobs to Boat or reads its settings", () => {
  for (const name of readdirSync(WORKFLOWS).filter((file) => file.endsWith(".yml"))) {
    assert.ok(!/boat/i.test(readFileSync(join(WORKFLOWS, name), "utf8")), `${name} still mentions Boat`);
  }
});

test("every allowlisted Blacksmith runner label is documented in ci-runners.md and optimize-ci reference.md", () => {
  const labels = [...new Set(Object.values(BLACKSMITH_ALLOWED).flatMap((jobs) => Object.values(jobs).flat()))].sort();
  for (const docPath of [".agents/guides/ci-runners.md", ".agents/skills/optimize-ci/reference.md"]) {
    const text = readFileSync(join(REPO, docPath), "utf8");
    for (const label of labels) {
      assert.ok(text.includes(`\`${label}\``), `${docPath} must document allowlisted runner ${label}`);
    }
  }
});
