import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";

const YAML = requirePackage("yaml");

const REPO = fileURLToPath(new URL("../../", import.meta.url));
const workflow = () => YAML.parse(readFileSync(join(REPO, ".github/workflows/windows.yml"), "utf8"));

test("Windows build jobs start zstd compression in background and join before upload", (t) => {
  const { jobs } = workflow();
  for (const jobId of ["gpui-x64-build", "gpui-arm64-build"]) {
    const { steps } = jobs[jobId];
    const build = steps.find((step) => step.id === "build");
    const compress = steps.find((step) => step.name === "Compress Windows binaries");
    assert.match(build.run, /zstd\.started/);
    assert.match(build.run, /zstd -T0 -1 ardia_app_host\.dll ardia_app_host\.pdb ardia-update-verify\.exe ardia_update_verify\.pdb/);
    assert.match(compress.run, /zstd\.status/);
    const dir = mkdtempSync(join(tmpdir(), "win-zstd-join-"));
    t.after(() => rmSync(dir, { recursive: true, force: true }));
    mkdirSync(join(dir, "win-build"), { recursive: true });
    writeFileSync(join(dir, "win-build/zstd.started"), "");
    writeFileSync(join(dir, "win-build/zstd.log"), "compressed ok\n");
    writeFileSync(join(dir, "win-build/zstd.status"), "0\n");
    const ok = spawnSync("bash", ["-eo", "pipefail", "-c", compress.run], {
      encoding: "utf8",
      env: { ...process.env, RUNNER_TEMP: dir },
    });
    assert.equal(ok.status, 0, ok.stdout + ok.stderr);
    assert.match(ok.stdout, /compressed ok/);
    writeFileSync(join(dir, "win-build/zstd.status"), "1\n");
    const fail = spawnSync("bash", ["-eo", "pipefail", "-c", compress.run], {
      encoding: "utf8",
      env: { ...process.env, RUNNER_TEMP: dir },
    });
    assert.notEqual(fail.status, 0);
  }
});

test("Windows packaging overlaps dependency-check with make-installer and release-files with installer-check", () => {
  const { jobs } = workflow();
  for (const cpu of ["x64", "arm64"]) {
    const { steps } = jobs[`gpui-${cpu}`];
    const dep = steps.find((step) => step.name === "Verify every DLL dependency");
    const installer = steps.find((step) => step.id === "installer");
    const check = steps.find((step) => step.id === "installer-check");
    const expectedUpload = cpu === "x64" ? "windows-release-${{ env.SLUG }}" : "windows-release-arm64";
    const releaseUpload = steps.find((step) => step.with?.name === expectedUpload);
    assert.match(dep.if, /env\.FULL != 'true'/);
    assert.match(installer.run, /scripts\/windows\/dependency-check\.ps1/);
    assert.match(installer.run, /scripts\/windows\/make-installer\.ps1/);
    assert.match(check.run, /scripts\/windows\/release-files\.ps1/);
    assert.match(check.run, /scripts\/windows\/installer-check\.ps1/);
    assert.match(releaseUpload.if, /steps\.installer-check\.outcome == 'success'/);
    assert.equal(steps.some((step) => step.id === "release-files"), false);
  }
});

test("every Windows installer check runs once per CPU, and a release runs them on the installer it ships", () => {
  const { jobs } = workflow();
  const script = readFileSync(join(REPO, "scripts/windows/installer-check.ps1"), "utf8");
  const parts = ["1", "2", "3", "4"];
  assert.match(script, /\[ValidateSet\("all", "1", "2", "3", "4"\)\]\[string\[\]\]\$Shard = "all"/);
  assert.match(script, /function Test-InShard\(\[string\]\$part\) \{ return \$Shard -contains "all" -or \$Shard -contains \$part \}/);
  const cases = script.split("\n").filter((line) => /@\{.*Who = "/.test(line));
  assert.deepEqual(cases.map((line) => line.match(/@\{ Shard = "([1-4])"; Who = "/)?.[1]), ["2", "2", "3", "4"]);
  assert.match(script, /\$cases = @\(\$cases \| Where-Object \{ Test-InShard \$_\.Shard \}\)/);
  const gates = [...script.matchAll(/Test-InShard ("?[^)\s]+)/g)].map((match) => match[1]);
  assert.deepEqual(gates, ["$_.Shard", '"1"', '"1"']);
  assert.equal(script.match(/\$Shard\b/g).length, 3);
  const shards = (run) => run.match(/installer-check\.ps1 .* -Shard ([\d, ]+?)(?: \})?$/m)[1].split(", ");
  for (const [cpu, runner] of [["x64", "windows-latest"], ["arm64", "windows-11-arm"]]) {
    const first = jobs[`gpui-${cpu}`].steps.find((step) => step.id === "installer-check");
    assert.equal(first.env.RELEASE_VERSION, "${{ inputs.version }}");
    assert.match(first.run, /if \(-not \$env:RELEASE_VERSION\) \{ scripts\/windows\/installer-check\.ps1 /);
    const update = jobs[`gpui-${cpu}-update`];
    assert.equal(update["runs-on"], runner);
    assert.match(update.if, /inputs\.version == ''/);
    const second = update.steps.at(-1);
    assert.equal(second.if, "${{ !cancelled() && steps.installer.outcome == 'success' }}");
    assert.deepEqual([...shards(first.run), ...shards(second.run)].sort(), parts);
    const app = (id) => jobs[id].steps.find((step) => step.id === "assemble").run;
    assert.equal(app(`gpui-${cpu}-update`), app(`gpui-${cpu}`));
    assert.match(update.steps.find((step) => step.id === "installer").run, /make-installer\.ps1 .* -FastCompression$/);

    const shipped = jobs[`gpui-${cpu}-installer`];
    assert.equal(shipped["runs-on"], runner);
    assert.deepEqual(shipped.needs, ["identity", `gpui-${cpu}`]);
    assert.match(shipped.if, new RegExp(`inputs\\.version != '' .*needs\\.gpui-${cpu}\\.result == 'success'`));
    assert.equal(shipped["continue-on-error"], undefined);
    assert.equal(shipped.strategy["fail-fast"], false);
    assert.deepEqual(shipped.strategy.matrix.shard.flatMap((shard) => shard.split(",")).sort(), parts);
    const download = shipped.steps.find((step) => step.uses?.startsWith("actions/download-artifact@"));
    assert.equal(download.with.name, "windows-release-${{ env.SLUG }}");
    assert.equal(shipped.env.SLUG, cpu);
    assert.ok(!shipped.steps.some((step) => step.run?.includes("make-installer.ps1 ")));
    const check = shipped.steps.at(-1);
    assert.match(check.run, /-windows-\$env:SLUG-setup\.exe"[\s\S]*\$recorded -cne "\$hash {2}\$name"[\s\S]*throw[\s\S]*Move-Item -LiteralPath \$shipped -Destination \$setup[\s\S]*installer-check\.ps1 -Setup \$setup -Shard \(\$env:CHECK_SHARD -split ","\)$/m);
  }
  const release = YAML.parse(readFileSync(join(REPO, ".github/workflows/release.yml"), "utf8")).jobs;
  assert.equal(release["windows-sign"].if, "${{ !cancelled() && needs.windows.result == 'success' }}");
  assert.equal(release.windows.uses, "./.github/workflows/windows.yml");
});
