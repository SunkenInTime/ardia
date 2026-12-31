import assert from "node:assert/strict";
import { test } from "node:test";
import { jobs, readYaml, workflows } from "./workflows.mjs";

const BLACKSMITH_ALLOWED = {
  "ci/root-tests": "blacksmith-8vcpu-ubuntu-2404",
  "ci/cli": "${{ matrix.runner == 'macos-26' && 'blacksmith-6vcpu-macos-26' || matrix.runner == 'ubuntu-24.04-arm' && 'blacksmith-8vcpu-ubuntu-2404-arm' || 'blacksmith-8vcpu-ubuntu-2404' }}",
  "_os-macos/scripts": "blacksmith-6vcpu-macos-26",
  "_os-linux/test": "${{ matrix.cpu == 'arm64' && 'blacksmith-8vcpu-ubuntu-2404-arm' || 'blacksmith-8vcpu-ubuntu-2404' }}",
  "_os-windows/test": "${{ matrix.cpu == 'arm64' && 'windows-11-arm' || inputs.mode == 'ci' && 'blacksmith-8vcpu-windows-2025' || 'windows-2025' }}",
};

test("long PR checks and the release's Linux checks use Blacksmith while its Windows checks and native Windows ARM64 stay on GitHub", () => {
  for (const [path, runner] of Object.entries(BLACKSMITH_ALLOWED)) {
    const [workflow, id] = path.split("/");
    assert.equal(workflows[workflow].jobs[id]["runs-on"], runner, path);
  }
});

test("extra actionlint runner labels are explicit, current and reserved for their declared jobs", () => {
  assert.equal(workflows["engine-android"].jobs.chromium["runs-on"], "blacksmith-32vcpu-ubuntu-2404");
  const allowed = readYaml("../actionlint.yaml")["self-hosted-runner"].labels;
  const found = new Set();
  for (const { name, id, job } of jobs) {
    if (job.uses) continue;
    const runner = job["runs-on"];
    assert.equal(typeof runner, "string");
    assert.doesNotMatch(runner, /self-hosted|vars\.|secrets\./i);
    for (const label of runner.match(/blacksmith-[\w-]+(?:;scheduling=flex)?|xcode-\d+/g) ?? []) {
      assert.ok(allowed.includes(label), name + "/" + id + " " + label);
      found.add(label);
      if (label === "blacksmith-32vcpu-ubuntu-2404") assert.equal(name + "/" + id, "engine-android/chromium");
      if (/^blacksmith-(12|16)/.test(label) && name.startsWith("_os-") && !["_os-linux/package", "_os-macos/clippy", "_os-windows/check", "_os-windows/clippy", "_os-windows/package"].includes(name + "/" + id)) assert.equal(id, "build");
    }
  }
  assert.deepEqual([...found].sort(), allowed.sort());
});

test("CI only starts paid jobs and reusable workflows after a trusted free vouch check", () => {
  const { gate, ...consumers } = workflows.ci.jobs;
  assert.equal(gate["runs-on"], "ubuntu-24.04");
  const [checkout, vouch, source, plan] = gate.steps;
  assert.match(checkout.with.ref, /github.event.repository.default_branch/);
  assert.equal(checkout.with["persist-credentials"], false);
  assert.match(vouch.with.script, /vouch\.gate\(/);
  for (const step of [source, plan]) assert.equal(step.if, "steps.vouch.outputs.run == 'true'");
  for (const job of Object.values(consumers)) {
    assert.ok([job.needs].flat().includes("gate"));
    assert.match(job.if, /^needs\.gate\.outputs\.run == 'true'/);
    assert.equal(job.secrets, undefined);
  }
  for (const [name, id] of [["engine", "vouch"], ["engine-android", "gate"], ["verify-formal", "gate"]]) {
    const gate = workflows[name].jobs[id];
    assert.equal(gate["runs-on"], "ubuntu-24.04");
    assert.match(JSON.stringify(gate.steps), /vouch\.gate/);
    assert.match(JSON.stringify(gate.steps), /default_branch/);
  }
  for (const job of Object.values(workflows["pr-gate"].jobs)) assert.equal(job["runs-on"], "ubuntu-24.04");
});

test("signing, Apple notarization, and publication are restricted to pinned GitHub runners", () => {
  const archive = workflows["release-mobile"].jobs.release;
  assert.equal(archive["runs-on"], "xcode-27");
  for (const { name, id, job } of jobs) {
    if (!/^(?:_os-|release)/.test(name) || job.uses || !JSON.stringify(job).includes("secrets.")) continue;
    if (job === archive) continue;
    if (name === "_os-windows" && id === "signpath") {
      assert.equal(job["runs-on"], "${{ matrix.cpu == 'arm64' && 'windows-11-arm' || 'windows-latest' }}");
      continue;
    }
    assert.match(job["runs-on"], /^(macos-26|ubuntu-24\.04(?:-arm)?|windows-2025)$|^\$\{\{ matrix.cpu == 'arm64' && 'ubuntu-24.04-arm' \|\| 'ubuntu-24.04' \}\}$/, name + "/" + id);
  }
  assert.equal(workflows["_os-macos"].jobs.sign["runs-on"], "macos-26");
});

test("the iPhone archive uses the Xcode version pinned in iPhone CI", () => {
  const developerDir = workflows._mobile.jobs.ios.env.DEVELOPER_DIR;
  assert.match(developerDir, /^\/Applications\/Xcode_27\.\d+(?:\.\d+)?\.app\/Contents\/Developer$/);
  assert.equal(workflows["release-mobile"].jobs.release.env.DEVELOPER_DIR, developerDir);
});

test("non-urgent runs request flex scheduling only on a schedule", () => {
  for (const name of ["verify-formal", "engine-pgo", "maintenance"]) {
    const scheduled = Object.values(workflows[name].jobs).map((job) => job["runs-on"]).filter((runner) => runner?.includes(";scheduling=flex"));
    assert.ok(scheduled.length > 0);
    for (const runner of scheduled) assert.match(runner, /github.event_name == 'schedule' && 'blacksmith-.*;scheduling=flex'/);
  }
});

test("SignPath runs only for an explicit manual request on GitHub Windows runners", () => {
  const doc = workflows.release;
  assert.deepEqual(Object.keys(doc.on), ["workflow_dispatch"]);
  const { inputs } = doc.on.workflow_dispatch;
  assert.equal(inputs.windows_signpath.default, false);
  assert.equal(inputs.signing_policy.default, "test-signing");
  assert.equal(inputs.cpu.default, "x64");
  const caller = doc.jobs["windows-signpath"];
  assert.equal(caller.uses, "./.github/workflows/_os-windows.yml");
  assert.equal(caller.with.mode, "signpath");
  assert.match(caller.if, /inputs.windows_signpath && github.actor == 'mantrakp04' && github.triggering_actor == 'mantrakp04'/);
  assert.match(doc.jobs["generalized-tests"].if, /inputs.windows_signpath == false/);
  const job = workflows["_os-windows"].jobs.signpath;
  assert.match(job.if, /inputs.mode == 'signpath' && github.event_name == 'workflow_dispatch'/);
  const { steps } = job;
  for (const step of steps) {
    if (step.uses && !step.uses.startsWith("./")) assert.match(step.uses, /@[a-f0-9]{40}$/);
    if (step.uses?.startsWith("actions/checkout@")) assert.equal(step.with["persist-credentials"], false);
  }
  const requests = steps.filter((step) => step.uses?.startsWith("signpath/github-action-submit-signing-request@"));
  assert.deepEqual(requests.map((step) => step.with["artifact-configuration-slug"]), ["windows-binaries", "windows-installer"]);
  assert.equal(JSON.stringify(job).match(/SIGNPATH_API_TOKEN/g)?.length, 2);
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
  const { steps } = workflows["_os-windows"].jobs.signpath;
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
