import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";
import "../lib/scratch-git.mjs";

const YAML = requirePackage("yaml");

const REPO = fileURLToPath(new URL("../../", import.meta.url));
const workflow = (name = "windows.yml") => YAML.parse(readFileSync(join(REPO, ".github/workflows", name), "utf8"));
const expression = (source, context) => Function("success", "startsWith", "format", `return ${source.replace(/\b(?:env|inputs|steps|github)\.[\w.-]+/g, (path) => JSON.stringify(context[path] ?? assert.fail(`${path} has no value`)))}`)(
  () => true, (text, prefix) => text.startsWith(prefix), (text, ...values) => text.replace(/\{(\d+)\}/g, (_, index) => values[index]));
const rendered = (value, context) => String(value).replace(/\$\{\{(.+?)\}\}/g, (_, source) => expression(source, context));
const rustEnv = () => YAML.parse(readFileSync(join(REPO, ".github/actions/rust-env/action.yml"), "utf8"));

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
    const dep = jobs[cpu === "x64" ? "gpui-x64-build" : "gpui-arm64"].steps.find((step) => step.name === "Verify every DLL dependency");
    const installer = steps.find((step) => step.id === "installer");
    const check = steps.find((step) => step.id === "installer-check");
    const expectedUpload = cpu === "x64" ? "windows-release-${{ env.SLUG }}" : "windows-release-arm64";
    const releaseUpload = steps.find((step) => step.with?.name === expectedUpload);
    assert.match(dep.if, cpu === "x64" ? /env\.SMOKE == 'true'/ : /env\.FULL != 'true'/);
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
  const parts = ["1", "2", "3", "4", "5", "6", "7"];
  assert.match(script, /\[ValidateSet\("all", "1", "2", "3", "4", "5", "6", "7"\)\]\[string\[\]\]\$Shard = "all"/);
  assert.match(script, /function Test-InShard\(\[string\]\$part\) \{ return \$Shard -contains "all" -or \$Shard -contains \$part \}/);
  const cases = script.split("\n").filter((line) => /@\{.*Who = "/.test(line));
  assert.deepEqual(cases.map((line) => line.match(/@\{ Shard = "([2-7])"; Who = "/)?.[1]), ["2", "7", "3", "4"]);
  assert.match(script, /if \(-not \$cases\[-1\]\.Installs\) \{ Invoke-Quietly \$installer "the install after the update checks" \}/);
  assert.match(script, /if \(Test-InShard "6"\) \{ & \(Join-Path \$PSScriptRoot "installer\\blocked\.test\.ps1"\) \}/);
  assert.match(script, /\$cases = @\(\$cases \| Where-Object \{ Test-InShard \$_\.Shard \}\)/);
  const gates = [...script.matchAll(/Test-InShard ("?[^)\s]+)/g)].map((match) => match[1]);
  assert.deepEqual(gates, ["$_.Shard", '"6"', '"1"', '"5"']);
  assert.equal(script.match(/\$Shard\b/g).length, 3);
  for (const [cpu, runner] of [["x64", "windows-latest"], ["arm64", "windows-11-arm"]]) {
    const first = jobs[`gpui-${cpu}`].steps.find((step) => step.id === "installer-check");
    assert.equal(first.env.RELEASE_VERSION, "${{ inputs.version }}");
    assert.match(first.run, /if \(-not \$env:RELEASE_VERSION\) \{ scripts\/windows\/installer-check\.ps1 /);
    const update = jobs[`gpui-${cpu}-update`];
    assert.equal(update["runs-on"], runner);
    assert.match(update.if, /inputs\.version == ''/);
    const second = update.steps.at(-1);
    assert.equal(second.if, "${{ !cancelled() && steps.installer.outcome == 'success' }}");
    assert.match(first.run, /installer-check\.ps1 .* -Shard 1 \}$/m);
    assert.equal(second.env.CHECK_SHARD, "${{ matrix.shard }}");
    assert.match(second.run, /installer-check\.ps1 .* -WaitLimitMs \$env:WAIT_LIMIT_MS -Shard \$env:CHECK_SHARD$/);
    assert.equal(update.strategy["fail-fast"], false);
    const packaging = jobs[`gpui-${cpu}`].steps;
    const blocked = packaging.findIndex((step) => step.run === "scripts/windows/installer/blocked.test.ps1");
    assert.equal(packaging[blocked].if, "env.FULL == 'true' && inputs.version == ''");
    assert.ok(packaging.findIndex((step) => step.id === "prep") < blocked && blocked < packaging.findIndex((step) => step.env?.BINS));
    assert.deepEqual(["1", ...update.strategy.matrix.shard, "6"].sort(), parts);
    const app = (id) => jobs[id].steps.find((step) => step.id === "assemble").run;
    assert.equal(app(`gpui-${cpu}-update`), app(`gpui-${cpu}`));
    assert.match(update.steps.find((step) => step.id === "installer").run, /make-installer\.ps1 .* -FastCompression$/);

    const shipped = jobs[`gpui-${cpu}-installer`];
    assert.equal(shipped["runs-on"], runner);
    assert.deepEqual(shipped.needs, ["identity", `gpui-${cpu}`]);
    assert.match(shipped.if, new RegExp(`inputs\\.version != '' .*needs\\.gpui-${cpu}\\.result == 'success'`));
    assert.equal(shipped["continue-on-error"], undefined);
    assert.equal(shipped.strategy["fail-fast"], false);
    const shards = shipped.strategy.matrix.shard.map((shard) => shard.split(","));
    assert.deepEqual(shards.flat().sort(), parts);
    assert.ok(!shards.some((shard) => shard.includes("2") && shard.includes("5")), `${cpu} runs the two slowest parts, 2 and 5, on separate runners`);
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

test("test runners finish their setup before they wait, and the build hands over its binaries before it saves caches", () => {
  const { jobs } = workflow();
  for (const cpu of ["x64", "arm64"]) {
    const build = jobs[`gpui-${cpu}-build`].steps;
    const at = (steps, match) => steps.findIndex(match);
    const upload = at(build, (step) => step.with?.name === `windows-${cpu}-bins`);
    assert.ok(upload > 0 && upload < at(build, (step) => step.uses === "./.github/actions/rust-cache-save"));
    const [note, share] = build.slice(-2);
    assert.equal(note.if, "${{ !success() }}");
    assert.equal(share.with.name, "windows-${{ env.SLUG }}-build-failed-${{ github.run_attempt }}");
    for (const id of [`gpui-${cpu}`, `gpui-${cpu}-update`, ...(cpu === "x64" ? ["gpui-x64-smoke"] : [])]) {
      const { env, steps } = jobs[id];
      const wait = at(steps, (step) => step.env?.BINS);
      assert.equal(env.SLUG, cpu);
      assert.ok(env.PACKAGE_BUILD);
      assert.equal(steps[wait].env.BINS, "windows-${{ env.SLUG }}-bins");
      assert.equal(steps[wait].env.BUILD_FAILED, share.with.name);
      assert.equal(steps[wait].env.BUILT_SINCE, "${{ needs.identity.outputs.started }}");
      assert.ok(jobs[id].needs.includes("identity") && jobs.identity.outputs.started);
      assert.ok(Number(steps[wait].env.WAIT_MINUTES) > jobs[`gpui-${cpu}-build`]["timeout-minutes"], "the wait outlasts the build");
      assert.ok(jobs[id]["timeout-minutes"] > Number(steps[wait].env.WAIT_MINUTES) + 30);
      assert.equal(steps[wait + 1].with.name, steps[wait].env.BINS);
      assert.equal(steps[wait + 4].id, "bins");
      for (const step of steps.slice(wait)) assert.doesNotMatch(step.uses ?? "", /checkout|cache\/restore|setup-node/);
      assert.match(steps.find((step) => step.id === "assemble").if, /steps\.bins\.outcome == 'success'/);
    }
  }
});

test("the wait for a build's binaries ends when they arrive, when the build fails or at its limit", async () => {
  const { script } = workflow().jobs["gpui-x64"].steps.find((step) => step.env?.BINS).with;
  const claims = Buffer.from(JSON.stringify({ scp: "Actions.Other Actions.Results:run-id:job-id" })).toString("base64url");
  const wait = async (replies, minutes = "50") => {
    const env = { ACTIONS_RUNTIME_TOKEN: `h.${claims}.s`, ACTIONS_RESULTS_URL: "https://results.test/", BINS: "windows-x64-bins", BUILD_FAILED: "windows-x64-build-failed-2", BUILT_SINCE: "2026-12-26T10:00:00Z", WAIT_MINUTES: minutes, LOOKS: "1" };
    let now = 0;
    const calls = [];
    const failures = [];
    const fetch = async (url, options) => {
      calls.push([url.href, JSON.parse(options.body), options.headers.authorization]);
      const reply = replies[Math.min(calls.length, replies.length) - 1];
      if (reply instanceof Error) throw reply;
      return typeof reply === "number" ? { ok: false, status: reply } : { ok: true, json: async () => (reply ? { artifacts: reply.map((entry) => ({ created_at: "2026-12-26T10:02:00.5Z", ...(typeof entry === "string" ? { name: entry } : entry) })) } : {}) };
    };
    const run = new Function("process", "core", "fetch", "setTimeout", "Date", `return (async () => {${script}})();`);
    await run({ env }, { info() {}, setFailed: (message) => failures.push(message) }, fetch, (resolve, ms) => { now += ms; resolve(); }, { now: () => now, parse: Date.parse });
    return { calls, failures };
  };
  const arrived = await wait([null, new Error("reset"), 503, ["windows-arm64-bins"], ["windows-x64-bins"]]);
  assert.deepEqual([arrived.calls.length, arrived.failures], [5, []]);
  assert.deepEqual(arrived.calls[0], [
    "https://results.test/twirp/github.actions.results.api.v1.ArtifactService/ListArtifacts",
    { workflow_run_backend_id: "run-id", workflow_job_run_backend_id: "job-id" }, `Bearer h.${claims}.s`,
  ]);
  const old = { name: "windows-x64-bins", created_at: "2026-12-26T09:50:00Z" };
  assert.equal((await wait([[old], [old], ["windows-x64-bins"]])).calls.length, 3, "re-running every job never tests the last attempt's binaries");
  assert.match((await wait([[old], [old, "windows-x64-build-failed-2"]])).failures.join(), /build failed/);
  const bins = (minute) => ({ name: "windows-x64-bins", created_at: `2026-12-26T10:${minute}:00Z` });
  const failure = (attempt, minute, cpu = "x64") => ({ name: `windows-${cpu}-build-failed-${attempt}`, created_at: `2026-12-26T10:${minute}:00Z` });
  const reused = await wait([[bins("02"), failure(1, "03", "arm64")]]);
  assert.deepEqual([reused.calls.length, reused.failures], [1, []], "re-running only a test job reuses the binaries of the build that passed");
  const retried = await wait([[bins("02"), failure(1, "03")], [failure(1, "03")], [bins("09"), failure(1, "03")]]);
  assert.deepEqual([retried.calls.length, retried.failures], [3, []], "binaries of an attempt that failed after its upload wait for the retried build");
  const again = await wait([[bins("02"), failure(1, "03")], [bins("09"), failure(1, "03"), failure(2, "10")]]);
  assert.equal(again.calls.length, 2);
  assert.match(again.failures.join(), /build failed/, "this attempt's failure counts even when its binaries arrived");
  const failed = await wait([["windows-x64-build-failed-1"], ["windows-x64-build-failed-2"]]);
  assert.equal(failed.calls.length, 2, "an earlier attempt's failure is ignored");
  assert.match(failed.failures.join(), /build failed/);
  const late = await wait([null], "2");
  assert.match(late.failures.join(), /didn't arrive in 2 minutes/);
  assert.equal(late.calls.length, 61, "one look every 2 seconds for 2 minutes");
});

test("Arm64 test runners repeat the Defender exclusions before they install anything", () => {
  const { jobs } = workflow();
  for (const id of ["gpui-arm64", "gpui-arm64-update"]) {
    const { steps } = jobs[id];
    const retry = steps.findIndex((step) => step.run?.endsWith('defender-exclusions.ps1"'));
    assert.ok(retry > steps.findIndex((step) => step.id === "prep"));
    assert.ok(retry < steps.findIndex((step) => /blocked\.test\.ps1|installer-check\.ps1/.test(step.run ?? "")));
    assert.ok(retry < steps.findIndex((step) => step.env?.BINS), "the runner is idle while it waits for the build");
    assert.deepEqual([steps[retry]["continue-on-error"], steps[retry]["timeout-minutes"], steps[retry].shell], [true, 1, "powershell"]);
  }
});

test("only the Arm64 checks shorten the installer's wait, so pull requests on x64 and every release wait the 30 s that ship", () => {
  const { jobs } = workflow();
  assert.equal(jobs["gpui-x64-update"].env.WAIT_LIMIT_MS, "30000");
  assert.equal(jobs["gpui-arm64-update"].env.WAIT_LIMIT_MS, "3000");
  for (const id of ["gpui-x64", "gpui-arm64", "gpui-x64-installer", "gpui-arm64-installer"]) assert.doesNotMatch(JSON.stringify(jobs[id]), /WaitLimitMs|WAIT_LIMIT_MS/, id);
  const check = readFileSync(join(REPO, "scripts/windows/installer-check.ps1"), "utf8");
  assert.match(check, /\[ValidateRange\(1000, 30000\)\]\[int\]\$WaitLimitMs = 30000/);
  assert.match(check, /if \(\$WaitLimitMs -ne 30000\) \{ \$arguments \+= "\/waitlimit=\$WaitLimitMs" \}/);
  assert.match(check, /if \(-not \$case\.Installs -and \$update\.Waited -lt \$WaitLimitMs\) \{ throw /);
  const setup = readFileSync(join(REPO, "scripts/windows/installer/Ardia.iss"), "utf8");
  assert.match(setup, /StrToIntDef\(ExpandConstant\('\{param:waitlimit\|30000\}'\), 30000\);\s+if \(Result < 0\) or \(Result > 30000\) then Result := 30000;/);
  assert.match(setup, /while RelaunchAsked and AppBlocksUpdate and \(Waited < WaitLimit\) do/);
  assert.match(setup, /for ' \+ IntToStr\(Waited\) \+ ' ms, so the update stops/, "the log says how long setup really waited");
  assert.doesNotMatch(readFileSync(join(REPO, "crates/ardia-app/src/windows_updates/at_quit.rs"), "utf8"), /waitlimit/i);
});

test("main shares its x64 and Arm64 Cargo caches after everyone else's files, and only a full cache miss restores them", () => {
  const { jobs } = workflow();
  const names = new Set();
  const kinds = [
    { version: "", infix: "", owner: "windows.yml", days: "3" },
    { version: "0.2.54", infix: "-release", owner: "release.yml", days: "7" },
  ];
  for (const cpu of ["x64", "arm64"]) {
    const { env, permissions, steps } = jobs[`gpui-${cpu}-build`];
    assert.equal(permissions.actions, "read", `${cpu} can list main's copies`);
    const at = (match) => steps.findIndex(match);
    const copy = at((step) => step.id === "cache-copy");
    const saved = at((step) => step.uses === "./.github/actions/rust-cache-save");
    const bins = at((step) => step.with?.name === `windows-${cpu}-bins`);
    assert.ok(bins >= 0 && bins < saved && saved < copy);
    const upload = steps[copy + 1];
    assert.equal(upload.if, "steps.cache-copy.outputs.ready == 'true'");
    for (const step of [steps[copy], upload]) assert.equal(step["continue-on-error"], true);
    assert.deepEqual([upload.with.archive, upload.with.overwrite], [false, true]);
    const rust = steps.find((step) => step.id === "env").with;
    for (const { version, infix, owner, days } of kinds) {
      const context = { "inputs.version": version, "env.SLUG": env.SLUG, "steps.windows-rust.outputs.channel": "1.90.0" };
      const read = (value) => rendered(value.replace("${{ runner.temp }}", "/tmp"), context);
      const name = `windows-${cpu}${infix}-cargo-1.90.0.tar.zst`;
      assert.equal(read(steps[copy].env.COPY), name);
      assert.equal(read(upload.with.path), `/tmp/${name}`);
      assert.equal(read(upload.with.name), name, "overwrite deletes by name");
      assert.equal(read(String(upload.with["retention-days"])), days, `${owner} keeps ${name} ${days} days`);
      assert.equal(read(rust.fallback_artifact), name, "the build restores the copy main uploads");
      for (const path of [rust.fallback_workflow, steps[copy].env.WORKFLOW_PATH]) assert.equal(read(path), `.github/workflows/${owner}`, `${name} comes only from ${owner}`);
      names.add(name);
    }
    const uploads = (more) => expression(steps[copy].if.match(/^\$\{\{(.+)\}\}$/)[1], {
      "env.PACKAGE_BUILD": "true", "steps.env.outputs.save": "true", "inputs.version": "", "github.ref": "refs/heads/main",
      "github.event_name": "workflow_dispatch", "github.repository": "o/r", "github.workflow_ref": "o/r/.github/workflows/windows.yml@refs/heads/main", ...more,
    });
    const release = { "inputs.version": "0.2.54", "github.workflow_ref": "o/r/.github/workflows/release.yml@refs/heads/main" };
    for (const more of [{}, { "github.event_name": "push" }, release]) assert.equal(uploads(more), true, `${cpu} ${JSON.stringify(more)}`);
    for (const base of [{}, release]) {
      for (const more of [{ "github.ref": "refs/heads/topic" }, { "github.ref": "refs/tags/v0.2.54" }, { "github.event_name": "pull_request" }, { "steps.env.outputs.save": "false" }, { "env.PACKAGE_BUILD": "false" }]) {
        assert.equal(uploads({ ...base, ...more }), false, `${cpu} ${JSON.stringify({ ...base, ...more })}`);
      }
    }
    assert.equal(uploads({ ...release, "github.event_name": "push" }), false, "only a dispatched release shares its cache");
    for (const ref of ["o/r/.github/workflows/windows.yml@refs/heads/main", "fork/r/.github/workflows/release.yml@refs/heads/main"]) {
      assert.equal(uploads({ ...release, "github.workflow_ref": ref }), false, `${ref} never supplies a release's cache`);
    }
  }
  assert.equal(names.size, 4, "no CPU or profile ever unpacks another's target");
  const action = rustEnv().runs.steps;
  const fetch = action.findIndex((step) => step.run?.includes('windows-cache.sh" fetch'));
  for (const id of ["main-cache", "cache"]) {
    assert.ok(action.findIndex((step) => step.id === id) < fetch);
    assert.ok(action[fetch].if.includes(`steps.${id}.outputs.cache-matched-key == ''`), id);
  }
  assert.match(action[fetch + 1].run, /windows-cache\.sh" unpack$/);
  assert.ok(fetch < action.findIndex((step) => step.name === "Rust toolchain"), "the copy arrives while Rust installs");
  assert.equal(action[fetch].env.WORKFLOW_PATH, "${{ inputs.fallback_workflow }}");
});

test("main shares its Windows test cache after the tests, the save and its marker, under a name only gpui.yml restores", () => {
  const { permissions, steps } = workflow("gpui.yml").jobs["windows-build"];
  assert.deepEqual(permissions, { actions: "read", contents: "read" });
  const at = (match) => steps.findIndex(match);
  const copy = at((step) => step.id === "cache-copy");
  const saved = at((step) => step.uses === "./.github/actions/rust-cache-save");
  const tests = at((step) => step.name === "Tests and harnesses");
  assert.ok(tests >= 0 && tests < saved && saved < at((step) => step.with?.name === "gpui-windows-cache-saved"));
  assert.ok(at((step) => step.with?.name === "gpui-windows-cache-saved") < copy, "a slow upload never delays the marker");
  const upload = steps[copy + 1];
  assert.equal(upload.if, "steps.cache-copy.outputs.ready == 'true'");
  for (const step of [steps[copy], upload]) assert.equal(step["continue-on-error"], true);
  const name = "gpui-windows-cargo-cache-x64-${{ steps.windows-rust.outputs.channel }}.tar.zst";
  assert.equal(steps[copy].env.COPY, name);
  assert.deepEqual(upload.with, { name, path: "${{ runner.temp }}/" + name, archive: false, overwrite: true, "if-no-files-found": "error", "retention-days": 2 });
  const rust = steps.find((step) => step.id === "env").with;
  assert.equal(rust.fallback_artifact, name, "the build restores the copy main uploads");
  assert.equal(rust.fallback_workflow, ".github/workflows/gpui.yml");
  for (const step of Object.values(workflow().jobs).flatMap((job) => job.steps ?? [])) {
    assert.ok(!JSON.stringify(step).includes("gpui-windows-cargo-cache"), "windows.yml never names the test cache's copy");
  }
});

test("a missing Cargo cache comes from main's newest copy, never a fork's, a branch's or another workflow's, and a broken one leaves nothing", (t) => {
  if (spawnSync("zstd", ["--version"]).status !== 0) return t.skip("requires zstd");
  const dir = mkdtempSync(join(tmpdir(), "cargo-copy-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const bin = join(dir, "bin");
  for (const path of ["bin", "System32", "payload/target", "ws"]) mkdirSync(join(dir, path), { recursive: true });
  writeFileSync(join(dir, "payload/target/marker"), "main".repeat(20000));
  const sh = (name, body) => writeFileSync(join(bin, name), `#!/bin/bash\n${body}\n`, { mode: 0o755 });
  const tar = spawnSync("bash", ["--norc", "-c", "command -v tar"], { encoding: "utf8" }).stdout.trim();
  symlinkSync(tar, join(dir, "System32/tar.exe"));
  assert.equal(spawnSync(tar, ["-cf", join(dir, "copy.tar"), "-C", join(dir, "payload"), "target"]).status, 0);
  assert.equal(spawnSync("zstd", ["-q", "--long=27", "--rm", "-o", join(dir, "copy.tar.zst"), join(dir, "copy.tar")]).status, 0);
  sh("cygpath", '[ "$1" = -m ] && echo "$2" || echo "$SYSTEMROOT"');
  sh("timeout", 'shift; exec "$@"');
  sh("gh", 'echo "$2" >> "$LOG"; case $2 in */actions/runs/*) jq -er ".[\\"${2##*/}\\"] | $4" "$RUNS" ;; *) jq -r "$4" "$LIST" ;; esac');
  sh("curl", `while [ $# -gt 1 ]; do case $1 in -r) range=$2; shift ;; -o) out=$2; shift ;; -w) url=1; shift ;; esac; shift; done
if [ -n "\${url:-}" ]; then echo "$1" >> "$LOG"; printf https://blob.test/copy; exit; fi
[ "$1" = https://blob.test/copy ] || exit 9
[ "\${range%%-*}" = 0 ] && sleep 0.3
if [ "\${range%%-*}" != 0 ] && [ -n "\${LOSES:-}" ]; then exit 22; fi
tail -c "+$((\${range%%-*} + 1))" "$BODY" | head -c "$((\${range#*-} - \${range%%-*} + 1))" > "$out"`);
  const copy = (id, hour, from = {}, more = {}) => ({ id, size_in_bytes: statSync(join(dir, "copy.tar.zst")).size, expired: false, created_at: `2026-12-26T${hour}:00:00Z`, workflow_run: { id: id * 100, head_branch: "main", repository_id: 1, head_repository_id: 1, ...from }, ...more });
  const windows = { path: ".github/workflows/windows.yml", event: "push" };
  const gpui = { path: ".github/workflows/gpui.yml", event: "push" };
  const fetch = (artifacts, body = "copy.tar.zst", more = {}, runs = {}) => {
    const log = join(dir, "log");
    const ws = join(dir, "ws");
    writeFileSync(log, "");
    rmSync(join(ws, ".cargo-cache-restore"), { recursive: true, force: true });
    writeFileSync(join(dir, "list.json"), JSON.stringify({ artifacts }));
    writeFileSync(join(dir, "runs.json"), JSON.stringify({ ...Object.fromEntries(artifacts.map((entry) => [entry.workflow_run.id, windows])), ...runs }));
    const run = spawnSync("bash", ["--norc", join(REPO, ".github/actions/rust-env/windows-cache.sh"), "fetch"], {
      cwd: ws, encoding: "utf8",
      env: { ...process.env, PATH: `${bin}:${process.env.PATH}`, SYSTEMROOT: dir, RUNNER_TEMP: dir, GITHUB_WORKSPACE: ws, GITHUB_REPOSITORY: "o/r", GITHUB_API_URL: "https://api.test", GH_TOKEN: "t", ARTIFACT: "copy.tar.zst", WORKFLOW_PATH: windows.path, LOG: log, LIST: join(dir, "list.json"), RUNS: join(dir, "runs.json"), BODY: join(dir, body), ...more },
    });
    const left = join(ws, ".cargo-cache-restore");
    return { status: run.status, asked: readFileSync(log, "utf8").trim().split("\n"), left: existsSync(left) ? readdirSync(left) : [], out: run.stdout + run.stderr };
  };
  const good = fetch([copy(4, "09"), copy(5, "11"), copy(6, "12", { head_repository_id: 2 }), copy(7, "13", { head_branch: "topic" }), copy(8, "14", {}, { expired: true })]);
  assert.equal(good.status, 0, good.out);
  assert.deepEqual(good.asked, ["repos/o/r/actions/artifacts?name=copy.tar.zst&per_page=30", "repos/o/r/actions/runs/500", "https://api.test/repos/o/r/actions/artifacts/5/zip"]);
  assert.deepEqual(good.left, ["ready"]);
  assert.equal(readFileSync(join(dir, "ws/.cargo-cache-restore/ready/target/marker"), "utf8"), "main".repeat(20000), "16 parts arrive in order");
  const none = fetch([copy(6, "12", { head_repository_id: 2 })]);
  assert.deepEqual([none.status, none.asked.length, none.left], [0, 1, []], none.out);
  const lookups = ({ asked }) => asked.slice(1).map((url) => url.replace(/^.*\/actions\//, ""));
  const strangers = {
    900: gpui,
    800: { ...windows, event: "pull_request" },
    700: { path: ".github/workflows/windows.yml.yml", event: "push" },
    600: undefined,
  };
  const theirs = [copy(6, "12"), copy(7, "13"), copy(8, "14"), copy(9, "15")];
  const skipped = ["runs/900", "runs/800", "runs/700", "runs/600"];
  const older = fetch([copy(4, "09"), copy(5, "11"), ...theirs], "copy.tar.zst", {}, { ...strangers, 500: { path: `${windows.path}@main`, event: "workflow_dispatch" } });
  assert.deepEqual([older.status, lookups(older), older.left], [0, [...skipped, "runs/500", "artifacts/5/zip"], ["ready"]], older.out);
  const nobody = fetch(theirs, "copy.tar.zst", {}, strangers);
  assert.deepEqual([nobody.status, lookups(nobody), nobody.left], [0, skipped, []], nobody.out);
  const crowd = [1, 2, 3, 4, 5, 6, 7].map((id) => copy(id, `1${id}`));
  const capped = fetch(crowd, "copy.tar.zst", {}, Object.fromEntries(crowd.map((entry) => [entry.workflow_run.id, strangers[900]])));
  assert.deepEqual([capped.status, lookups(capped).length, capped.left], [0, 5, []], "at most five runs are looked up");
  for (const [mine, other] of [[gpui, windows], [windows, gpui]]) {
    const wants = { WORKFLOW_PATH: mine.path };
    const theirsOnly = fetch([copy(5, "11")], "copy.tar.zst", wants, { 500: other });
    assert.deepEqual([theirsOnly.status, lookups(theirsOnly), theirsOnly.left], [0, ["runs/500"], []], theirsOnly.out);
    const pulled = fetch([copy(5, "11")], "copy.tar.zst", wants, { 500: { ...mine, event: "pull_request" } });
    assert.deepEqual([pulled.status, lookups(pulled), pulled.left], [0, ["runs/500"], []], pulled.out);
    const both = fetch([copy(4, "09"), copy(5, "11")], "copy.tar.zst", wants, { 400: mine, 500: other });
    assert.deepEqual([both.status, lookups(both), both.left], [0, ["runs/500", "runs/400", "artifacts/4/zip"], ["ready"]], both.out);
  }
  const unnamed = fetch([copy(5, "11")], "copy.tar.zst", { WORKFLOW_PATH: "" });
  assert.notEqual(unnamed.status, 0, "no trusted workflow means no copy");
  assert.deepEqual([unnamed.asked, unnamed.left], [[""], []]);
  writeFileSync(join(dir, "broken"), "<html>gateway timeout</html>");
  const broken = fetch([copy(5, "11")], "broken");
  assert.notEqual(broken.status, 0);
  assert.deepEqual(broken.left, []);
  const lost = fetch([copy(5, "11")], "copy.tar.zst", { LOSES: "1" });
  assert.notEqual(lost.status, 0, "a part that never arrives fails the restore");
  assert.deepEqual([lost.left, readdirSync(dir).filter((name) => name.startsWith("cargo-copy."))], [[], []]);
});

test("main uploads another Cargo cache copy unless its own workflow's newest one is under 6 hours old with the same Cargo.lock", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "cargo-copy-age-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const bin = join(dir, "bin");
  const ws = join(dir, "ws");
  const script = ".github/actions/rust-env/windows-cache.sh";
  for (const path of [bin, join(ws, "target"), join(ws, ".github/actions/rust-env")]) mkdirSync(path, { recursive: true });
  writeFileSync(join(ws, script), readFileSync(join(REPO, script)));
  writeFileSync(join(ws, "Cargo.lock"), "version = 4\n");
  const git = (...args) => {
    const run = spawnSync("git", ["-c", "user.name=t", "-c", "user.email=t@example.com", ...args], { cwd: ws, encoding: "utf8" });
    assert.equal(run.status, 0, run.stderr);
    return run.stdout.trim();
  };
  git("init", "-q");
  git("add", "Cargo.lock");
  git("commit", "-qm", "lock");
  const lock = git("rev-parse", "HEAD:Cargo.lock");
  const sh = (name, body) => writeFileSync(join(bin, name), `#!/bin/bash\n${body}\n`, { mode: 0o755 });
  sh("cygpath", 'echo "$2"');
  sh("timeout", '[ "$1" = "${EXPIRES:-}" ] && exit 124; shift; exec "$@"');
  sh("gh", `echo "$2" >> "$LOG"
case $2 in "\${FAILS:-none}"*) echo "HTTP 502" >&2; exit 1 ;; esac
case $2 in
  */actions/runs/*) jq -er ".[\\"\${2##*/}\\"] | $4" "$RUNS" ;;
  */contents/*) jq -er ".[\\"\${2##*ref=}\\"] | $4" "$LOCKS" ;;
  *) jq -r "$4" "$LIST" ;;
esac`);
  const hoursAgo = (hours) => new Date(Date.now() - hours * 3600000).toISOString().replace(/\.\d+Z$/, "Z");
  const copy = (id, hours, from = {}, more = {}) => ({ id, size_in_bytes: 9, expired: false, created_at: hoursAgo(hours), workflow_run: { id: id * 100, head_sha: `sha${id}`, head_branch: "main", repository_id: 1, head_repository_id: 1, ...from }, ...more });
  const { jobs } = workflow();
  const builds = [["gpui.yml", workflow("gpui.yml").jobs["windows-build"]], ["windows.yml", jobs["gpui-x64-build"]], ["windows.yml", jobs["gpui-arm64-build"]]];
  for (const [file, { steps }] of builds) {
    const step = steps.find((entry) => entry.id === "cache-copy");
    const path = `.github/workflows/${file}`;
    const other = file === "gpui.yml" ? ".github/workflows/windows.yml" : ".github/workflows/gpui.yml";
    assert.equal(rendered(step.env.WORKFLOW_PATH, { "inputs.version": "" }), path);
    assert.equal(step.env.MATCHED_KEY, "${{ steps.env.outputs.matched_key }}", "an empty key means Blacksmith dropped the cache");
    assert.equal(step.env.GH_TOKEN, "${{ github.token }}");
    const uploads = (artifacts, { env = {}, runs = {}, locks = {}, list } = {}) => {
      const at = (name) => join(dir, name);
      const packed = join(ws, "target/cargo-cache.tar.zst");
      const named = at("copy.tar.zst");
      rmSync(named, { force: true });
      writeFileSync(packed, "packed");
      writeFileSync(at("log"), "");
      writeFileSync(at("output"), "");
      writeFileSync(at("list.json"), list ?? JSON.stringify({ artifacts }));
      writeFileSync(at("runs.json"), JSON.stringify({ ...Object.fromEntries(artifacts.map((entry) => [entry.workflow_run.id, { path, event: "push" }])), ...runs }));
      writeFileSync(at("locks.json"), JSON.stringify({ ...Object.fromEntries(artifacts.map((entry) => [entry.workflow_run.head_sha, { sha: lock }])), ...locks }));
      const run = spawnSync("bash", ["--noprofile", "--norc", "-eo", "pipefail", "-c", step.run], {
        cwd: ws, encoding: "utf8",
        env: { ...process.env, PATH: `${bin}:${process.env.PATH}`, SYSTEMROOT: dir, RUNNER_TEMP: dir, GITHUB_REPOSITORY: "o/r", GITHUB_EVENT_NAME: "push", GITHUB_OUTPUT: at("output"), GH_TOKEN: "t", COPY: "copy.tar.zst", WORKFLOW_PATH: path, MATCHED_KEY: "gpui-main-abc", LOG: at("log"), LIST: at("list.json"), RUNS: at("runs.json"), LOCKS: at("locks.json"), ...env },
      });
      assert.equal(run.status, 0, run.stdout + run.stderr);
      const ready = readFileSync(at("output"), "utf8") === "ready=true\n";
      assert.deepEqual([existsSync(named), existsSync(packed)], [ready, !ready], "the archive is renamed only for an upload");
      return { ready, asked: readFileSync(at("log"), "utf8").trim().split("\n").filter(Boolean), out: run.stdout + run.stderr };
    };
    const fresh = uploads([copy(4, 9), copy(5, 5.9)]);
    assert.equal(fresh.ready, false, fresh.out);
    assert.deepEqual(fresh.asked, ["repos/o/r/actions/artifacts?name=copy.tar.zst&per_page=30", "repos/o/r/actions/runs/500", "repos/o/r/contents/Cargo.lock?ref=sha5"]);
    assert.equal(uploads([copy(5, 1)], { runs: { 500: { path: `${path}@main`, event: "workflow_dispatch" } } }).ready, false, "a manual main run's copy counts");
    const refreshed = {
      "no copy": [[]],
      "a stale copy": [[copy(5, 6)]],
      "an expired copy": [[copy(5, 1, {}, { expired: true })]],
      "a branch's copy": [[copy(5, 1, { head_branch: "topic" })]],
      "a fork's copy": [[copy(5, 1, { head_repository_id: 2 })]],
      "another workflow's copy": [[copy(5, 1)], { runs: { 500: { path: other, event: "push" } } }],
      "a pull request's copy": [[copy(5, 1)], { runs: { 500: { path, event: "pull_request" } } }],
      "a stale copy under another workflow's fresh one": [[copy(4, 7), copy(5, 1)], { runs: { 500: { path: other, event: "push" } } }],
      "another Cargo.lock": [[copy(5, 1)], { locks: { sha5: { sha: "0".repeat(40) } } }],
      "another Cargo.lock over an older match": [[copy(4, 2), copy(5, 1)], { locks: { sha5: { sha: "0".repeat(40) } } }],
      "a commit without a Cargo.lock": [[copy(5, 1)], { locks: { sha5: {} } }],
      "a failed list": [[copy(5, 1)], { env: { FAILS: "repos/o/r/actions/artifacts" } }],
      "a failed run lookup": [[copy(5, 1)], { env: { FAILS: "repos/o/r/actions/runs" } }],
      "a failed run lookup over an older match": [[copy(4, 2), copy(5, 1)], { env: { FAILS: "repos/o/r/actions/runs/500" } }],
      "a failed Cargo.lock lookup": [[copy(5, 1)], { env: { FAILS: "repos/o/r/contents" } }],
      "a list that isn't JSON": [[copy(5, 1)], { list: "<html>gateway timeout</html>" }],
      "a slow list": [[copy(5, 1)], { env: { EXPIRES: "20" } }],
      "a slow Cargo.lock lookup": [[copy(5, 1)], { env: { EXPIRES: "10" } }],
      "a slow check": [[copy(5, 1)], { env: { EXPIRES: "30" } }],
      "no trusted workflow": [[copy(5, 1)], { env: { WORKFLOW_PATH: "" } }],
    };
    for (const [why, [artifacts, more]] of Object.entries(refreshed)) {
      const run = uploads(artifacts, more);
      assert.equal(run.ready, true, `${file}: ${why} ${run.out}`);
    }
    for (const env of [{ GITHUB_EVENT_NAME: "workflow_dispatch" }, { MATCHED_KEY: "" }]) {
      const run = uploads([copy(5, 1)], { env });
      assert.deepEqual([run.ready, run.asked], [true, []], "a manual run or a missing cache refreshes the copy without asking");
    }
  }
});
