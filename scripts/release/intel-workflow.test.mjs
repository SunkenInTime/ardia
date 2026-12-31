import assert from "node:assert/strict";
import { mkdirSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { spawnSync } from "node:child_process";
import { test } from "node:test";
import { requirePackage } from "../lib/packages.cjs";
import "../lib/scratch-git.mjs";
import { testFolder } from "../lib/test-folder.mjs";

const YAML = requirePackage("yaml");

const readWorkflow = (name) => YAML.parse(readFileSync(new URL(`../../.github/workflows/${name}.yml`, import.meta.url), "utf8"));
const { jobs } = readWorkflow("_os-macos");
const { macos, publish } = readWorkflow("release").jobs;

test("both Mac architectures build, sign and smoke-test their own release files", () => {
  assert.equal(macos.uses, "./.github/workflows/_os-macos.yml");
  assert.equal(macos.with.mode, "release");
  assert.equal(macos.with.version, "${{ inputs.version }}");
  for (const job of [jobs.build, jobs.sign, jobs.test]) {
    assert.ok(job.strategy.matrix.cpu.includes('["arm64", "x64"]'));
    assert.equal(job.env.ARDIA_ARCH, "${{ matrix.cpu == 'x64' && 'x86_64' || 'arm64' }}");
    assert.equal(job.env.DIST, "dist/${{ inputs.version }}${{ matrix.cpu == 'x64' && '-x86_64' || '' }}");
    assert.ok(job.steps.some((step) => step.uses?.startsWith("actions/setup-node@") && step.with["node-version"] === 24));
  }
  const releaseArtifact = (job, direction) => {
    const steps = job.steps.filter((step) => step.uses?.startsWith(`actions/${direction}-artifact@`) &&
      step.if === (job === jobs.sign ? undefined : "inputs.mode == 'release'"));
    assert.equal(steps.length, 1, `expected one release ${direction}`);
    return steps[0];
  };
  const upload = (job) => releaseArtifact(job, "upload");
  const download = (job) => releaseArtifact(job, "download");
  assert.equal(upload(jobs.build).with.name, "unsigned-macos-${{ matrix.cpu }}");
  assert.equal(upload(jobs.build).with.name, download(jobs.sign).with.name);
  assert.equal(upload(jobs.sign).with.name, "macos-${{ matrix.cpu }}");
  assert.equal(upload(jobs.sign).with.name, download(jobs.test).with.name);
  for (const job of [jobs.build, jobs.sign]) assert.equal(upload(job).with["if-no-files-found"], "error");
  assert.equal(jobs.sign.needs, "build");
  assert.deepEqual(jobs.test.needs, ["build", "sign"]);
  assert.ok(jobs.test.if.includes("needs.sign.result == 'success'"));
  const smoke = jobs.test.steps.find((step) => step.run?.includes("check-packages.sh"));
  assert.equal(smoke.if, "inputs.mode == 'release'");
  assert.match(smoke.run, /check-packages\.sh[\s\S]*ditto -x -k/);
});

test("Intel release smoke runs under Rosetta 2 on Blacksmith macOS 27 while arm64 and signing stay on GitHub macos-26", () => {
  assert.equal(jobs.sign["runs-on"], "macos-26");
  assert.equal(jobs.test["runs-on"], "${{ matrix.cpu == 'x64' && 'blacksmith-6vcpu-macos-27' || 'macos-26' }}");
  assert.doesNotMatch(JSON.stringify(jobs.test), /secrets\.|signing\.sh/);
  const smoke = jobs.test.steps.find((step) => step.run?.includes("launch-check.sh"));
  assert.equal(smoke.if, "inputs.mode == 'release'");
  assert.match(smoke.run, /ARDIA_ARCH" == x86_64[\s\S]*softwareupdate --install-rosetta --agree-to-license[\s\S]*launch-check\.sh/);
  assert.equal(jobs.ux["runs-on"], "macos-26", "the invariants need a Mac whose screen isn't locked");
  assert.ok(jobs.ux.steps.some((step) => step.name === "Navigation and UI invariants" && step.if === undefined));
});

test("only the protected signing job imports credentials and cleanup precedes upload", () => {
  for (const job of [jobs.build, jobs.test, jobs.ux]) assert.doesNotMatch(JSON.stringify(job), /secrets\.|signing\.sh/);
  for (const gate of ["inputs.mode == 'release'", "github.event_name == 'workflow_dispatch'", "github.ref == 'refs/heads/main'", "github.actor == 'mantrakp04'", "github.triggering_actor == 'mantrakp04'"]) assert.ok(jobs.sign.if.includes(gate));
  const { steps } = jobs.sign;
  const unpack = steps.findIndex((step) => step.run?.includes("scripts/release/unpack-build.py"));
  const setup = steps.findIndex((step) => step.run?.includes("signing.sh setup"));
  const sign = steps.findIndex((step) => step.run?.includes("--phase sign"));
  const cleanup = steps.findIndex((step) => step.run?.includes("signing.sh cleanup"));
  const upload = steps.findIndex((step) => step.uses?.startsWith("actions/upload-artifact@"));
  assert.ok(unpack > 0 && unpack < setup && setup < sign && sign < cleanup && cleanup < upload);
  assert.doesNotMatch(JSON.stringify(steps[unpack]), /secrets\./);
  assert.equal(steps[sign].env.GPUI_PORT_SHA, "${{ inputs.ref }}");
  assert.equal(steps[cleanup].if, "always()");
  assert.equal(steps[setup].env.SPARKLE_ED_PRIVATE_KEY, "${{ secrets.SPARKLE_ED_PRIVATE_KEY }}");
  assert.match(steps[unpack].run, /provenance_line .*"engine key"[\s\S]*ARDIACORE_FRAMEWORK_ENGINE=/);
});

test("publish validates before tagging, includes Intel and checks its outcome before reporting success", () => {
  const { steps } = publish;
  const validate = steps.findIndex((step) => step.run?.includes('publish.sh "$VERSION" --dry-run'));
  const tag = steps.findIndex((step) => step.run?.includes("git tag "));
  const primary = steps.findIndex((step) => step.id === "publish-arm64");
  const intel = steps.findIndex((step) => step.id === "publish-intel");
  assert.ok(validate > 0 && validate < tag && tag < primary && primary < intel);
  assert.match(steps[tag].if, /!inputs.dry_run/);
  assert.match(steps[primary].run, /PUBLISH_INTEL_DIST="\$RELEASE_DIST-x86_64"/);
  assert.equal(steps[intel].env.INTEL_OUTCOME, "${{ steps.publish-arm64.outputs.intel_outcome }}");
  assert.match(steps[intel].run, /--dry-run[\s\S]*INTEL_OUTCOME.*!= success[\s\S]*exit 1[\s\S]*Intel Mac published/);
});

test("Developer ID seals the app only after its unsigned Chromium framework and Swift shims", () => {
  const read = (file) => readFileSync(new URL(file, import.meta.url), "utf8");
  assert.match(read("export-sign.sh"), /export-developer-id\.sh" .*\\\n.*com\.ardia\.browser "\$dist"/);
  const exporter = read("../lib/export-developer-id.sh");
  assert.match(exporter, /libardia_translate\.dylib.*libardia_popovers\.dylib.*continue/);
  assert.match(exporter, /prepare-export\.sh[\s\S]*sign --options runtime --entitlements[\s\S]*codesign --verify --strict/);
  assert.match(read("prepare-export.sh"), /sign_as "\$identity" "\$fw"[\s\S]*sign_as "\$identity" --options runtime "\$shim_dylib"/);
  assert.match(read("verify.sh"), /codesign --verify --deep --strict "\$app"/);
});

test("both Mac builds reuse only matching Swift invocations and pass Metal through", { skip: process.platform === "win32" }, () => {
  const dir = realpathSync(testFolder("release-swift-"));
  for (const ARDIA_ARCH of ["arm64", "x86_64"]) {
    const tree = join(dir, ARDIA_ARCH);
    const swift = join(tree, "crates/app/swift");
    const folder = join(tree, "prepared");
    for (const module of ["translate", "popovers"]) {
      mkdirSync(join(swift, module), { recursive: true });
      writeFileSync(join(swift, module, "A.swift"), "original");
    }
    writeFileSync(join(tree, "xcrun"), `#!/bin/bash
if [[ $1 != swiftc ]]; then echo "$*"; exit; fi
while [[ $1 != -o ]]; do shift; done
echo compiled > "$2"
`, { mode: 0o755 });
    const env = { ...process.env, PATH: tree + ":" + process.env.PATH, GPUI_TREE: tree, ARDIA_ARCH };
    const prepared = spawnSync("scripts/release/swift-shims.py", [folder], { env });
    assert.equal(prepared.status, 0, prepared.stderr.toString());
    env.PATH = folder + ":" + env.PATH;
    const xcrun = (...args) => {
      const result = spawnSync("xcrun", args, { env, encoding: "utf8", timeout: 5000 });
      assert.equal(result.status, 0, result.stderr);
      return result.stdout + result.stderr;
    };
    assert.equal(xcrun("-sdk", "macosx", "metal"), "-sdk macosx metal\n");
    const source = join(swift, "popovers/A.swift");
    const compile = (flag) => xcrun("swiftc", "-parse-as-library", "-emit-library", "-Xlinker", "-install_name",
      "-Xlinker", "@rpath/libardia_popovers.dylib", "-module-name", "ArdiaPopovers", "-target", ARDIA_ARCH + "-apple-macos12.0",
      flag, "-swift-version", "5", "-o", join(tree, "libardia_popovers.dylib"), source);
    assert.match(compile("-O"), /Reused libardia_popovers/);
    mkdirSync(join(tree, "prep"));
    env.RUNNER_TEMP = tree;
    env.ARDIA_SWIFT_SHIMS = folder;
    writeFileSync(join(tree, "prep/swift.rc"), "0");
    writeFileSync(join(tree, "prep/swift.log"), "joined Swift preparation");
    assert.match(compile("-Onone"), /joined Swift preparation/);
    assert.doesNotMatch(compile("-Onone"), /Reused/);
    writeFileSync(source, "changed");
    assert.doesNotMatch(compile("-O"), /Reused/);
  }
});
