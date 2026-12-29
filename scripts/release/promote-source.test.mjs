import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, readFileSync, writeFileSync, mkdirSync, existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { test } from "node:test";
import { requirePackage } from "../lib/packages.cjs";
import "../lib/scratch-git.mjs";
import { testFolder } from "../lib/test-folder.mjs";

const YAML = requirePackage("yaml");

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const script = join(root, "scripts/release/promote-source.sh");
const workflowText = readFileSync(join(root, ".github/workflows/release.yml"), "utf8");
const workflow = YAML.parse(workflowText);
const { jobs } = workflow;

const SOURCE = "a".repeat(40);
const HEAD = "b".repeat(40);
const artifactsRequired = ["macos-arm64", "macos-x64", "linux-x64", "linux-arm64", "windows"];
const passedJobs = ["generalized-tests", "perf-gate", "publish"];

const sandbox = testFolder("promote-source-");
const bin = join(sandbox, "bin");
mkdirSync(bin);
writeFileSync(
  join(bin, "gh"),
  [
    "#!/usr/bin/env bash",
    'echo "$*" >> "$GH_LOG"',
    'case "$*" in',
    '  *"/compare/"*) printf "%s\\n" "$STUB_COMPARE"; exit "${STUB_COMPARE_RC:-0}" ;;',
    '  *"/contents/version.env"*) printf "%s\\n" "$STUB_VERSION_ENV" ;;',
    '  *"/artifacts"*) printf "%s" "$STUB_ARTIFACTS" ;;',
    '  *"/jobs"*) printf "%s" "$STUB_JOBS" ;;',
    '  *"/actions/runs/"*) printf "%s\\n" "$STUB_RUN"; exit "${STUB_RUN_RC:-0}" ;;',
    '  *) echo "unexpected gh $*" >&2; exit 9 ;;',
    "esac",
    "",
  ].join("\n"),
);
chmodSync(join(bin, "gh"), 0o755);

let counter = 0;
const promote = ({
  fromRun = "4242",
  dryRun = "false",
  skipPerf = "false",
  version = "0.2.52-nightly.4",
  head = HEAD,
  run = {},
  compare = "ahead",
  versionEnv,
  artifacts = artifactsRequired,
  jobsPassed = passedJobs,
  jobsSkipped = [],
  jobsFailed = [],
} = {}) => {
  const fields = {
    path: ".github/workflows/release.yml",
    event: "workflow_dispatch",
    status: "completed",
    conclusion: "success",
    sha: SOURCE,
    repo: "ardia-browser/ardia",
    branch: "main",
    title: `Release ${version} (dry run)`,
    ...run,
  };
  const dir = join(sandbox, `case-${counter++}`);
  mkdirSync(dir);
  const out = join(dir, "values");
  const log = join(dir, "gh.log");
  writeFileSync(log, "");
  const result = spawnSync("bash", [script, out], {
    encoding: "utf8",
    env: {
      PATH: `${bin}:${process.env.PATH}`,
      GH_LOG: log,
      FROM_RUN: fromRun,
      DRY_RUN: dryRun,
      SKIP_PERF: skipPerf,
      VERSION: version,
      GITHUB_REPOSITORY: "ardia-browser/ardia",
      GITHUB_SHA: head,
      STUB_RUN: [fields.path, fields.event, fields.status, fields.conclusion, fields.sha, fields.repo, fields.branch, fields.title].join("\u001f"),
      STUB_COMPARE: compare,
      STUB_VERSION_ENV: versionEnv ?? `ARDIA_VERSION=${version}\nARDIA_BUILD=159\nARDIA_MIN_MACOS=14.0`,
      STUB_ARTIFACTS: artifacts.map((name) => `${name}\n`).join(""),
      STUB_JOBS: [
        ...jobsPassed.map((name) => `${name}\tsuccess\n`),
        ...jobsSkipped.map((name) => `${name}\tskipped\n`),
        ...jobsFailed.map((name) => `${name}\tfailure\n`),
      ].join(""),
    },
  });
  const values = existsSync(out)
    ? Object.fromEntries(
        readFileSync(out, "utf8")
          .trim()
          .split("\n")
          .map((line) => line.split(/=(.*)/s).slice(0, 2)),
      )
    : null;
  return { ...result, values, calls: readFileSync(log, "utf8") };
};

const refused = (options, pattern) => {
  const result = promote(options);
  assert.notEqual(result.status, 0, result.stdout + result.stderr);
  assert.match(result.stdout, pattern);
  assert.equal(result.values, null, "a refused promotion writes no values");
  return result;
};

test("a passing dry run on an earlier commit of the same version is promoted and tagged on the commit it built", () => {
  const result = promote();
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.deepEqual(result.values, { tag_sha: SOURCE });
});

test("a dry run on the dispatched commit itself needs no ancestry lookup", () => {
  const result = promote({ head: SOURCE });
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.equal(result.values.tag_sha, SOURCE);
  assert.doesNotMatch(result.calls, /compare\//);
});

test("from_run is refused with dry_run=true or a non-numeric ID before GitHub is asked", () => {
  assert.equal(refused({ dryRun: "true" }, /dry_run=false/).calls, "");
  assert.equal(refused({ fromRun: "12a" }, /numeric workflow run ID/).calls, "");
  assert.equal(refused({ fromRun: "../runs/1" }, /numeric workflow run ID/).calls, "");
});

test("the source run must be a completed, successful release.yml dry run dispatched in this repository", () => {
  refused({ run: { path: ".github/workflows/gpui.yml" } }, /not \.github\/workflows\/release\.yml/);
  refused({ run: { event: "push" } }, /not workflow_dispatch/);
  refused({ run: { status: "in_progress", conclusion: "" } }, /ended in_progress\/, not completed\/success/);
  refused({ run: { conclusion: "failure" } }, /not completed\/success/);
  refused({ run: { repo: "someone/fork" } }, /not ardia-browser\/ardia/);
  refused({ run: { branch: "feature" } }, /did not run on main/);
  refused({ run: { title: "Release 0.2.52-nightly.4" } }, /not a dry run/);
  refused({ run: { sha: "" } }, /no commit SHA/);
});

test("the source commit must be the dispatched commit or an ancestor carrying the same version", () => {
  refused({ compare: "behind" }, /isn't this commit .* or one before it \(behind\)/);
  refused({ compare: "diverged" }, /isn't this commit .* or one before it \(diverged\)/);
  refused({ versionEnv: "ARDIA_VERSION=0.2.52-nightly.3\nARDIA_BUILD=158" }, /ARDIA_VERSION '0\.2\.52-nightly\.3' in version\.env, not 0\.2\.52-nightly\.4/);
  assert.equal(promote({ versionEnv: 'ARDIA_VERSION="0.2.52-nightly.4"' }).status, 0);
});

test("promotion requires every platform artifact and both release gates unless skip_perf waives a skipped perf-gate", () => {
  for (const name of artifactsRequired) {
    refused({ artifacts: artifactsRequired.filter((artifact) => artifact !== name) }, new RegExp(`lacks an unexpired ${name} artifact`));
  }
  for (const name of ["perf-gate", "publish"]) {
    refused({ jobsPassed: passedJobs.filter((job) => job !== name) }, new RegExp(`${name} job didn't pass`));
  }
  refused(
    { jobsPassed: ["generalized-tests", "publish"], jobsSkipped: ["perf-gate"] },
    /perf-gate job didn't pass/,
  );
  refused(
    { skipPerf: "true", jobsPassed: ["generalized-tests", "publish"], jobsFailed: ["perf-gate"] },
    /perf-gate job didn't pass/,
  );
  refused(
    { skipPerf: "true", jobsPassed: ["generalized-tests", "publish"] },
    /perf-gate job didn't pass/,
  );
  refused(
    { skipPerf: "true", jobsPassed: ["generalized-tests"], jobsSkipped: ["perf-gate", "publish"] },
    /publish job didn't pass/,
  );
  const waived = promote({
    skipPerf: "true",
    jobsPassed: ["generalized-tests", "publish"],
    jobsSkipped: ["perf-gate"],
  });
  assert.equal(waived.status, 0, waived.stdout + waived.stderr);
  assert.deepEqual(waived.values, { tag_sha: SOURCE });
});

const ownerLogin = readFileSync(join(root, ".github/OWNER.td"), "utf8")
  .split(/\r?\n/)
  .map((line) => line.trim())
  .find((line) => line && !line.startsWith("#"));
const statusFunctions = /\b(always|cancelled|failure|success)\(\)/;
const evaluate = (name, context) => {
  const job = jobs[name];
  const needs = [job.needs ?? []].flat();
  const raw = job.if === undefined ? "" : String(job.if).replace(/^\$\{\{\s*/, "").replace(/\s*\}\}$/, "");
  const implicitSuccess = !statusFunctions.test(raw);
  if (implicitSuccess && !needs.every((need) => context.results[need] === "success")) return false;
  if (!raw) return true;
  const actor = context.github?.actor ?? ownerLogin;
  const triggeringActor = context.github?.triggering_actor ?? actor;
  const js = raw
    .replace(/needs\.([a-z0-9-]+)\.result/g, (_, need) => JSON.stringify(context.results[need] ?? ""))
    .replace(/needs\.([a-z0-9-]+)\.outputs\.([a-z_]+)/g, (_, need, output) => JSON.stringify(context.outputs[need]?.[output] ?? ""))
    .replace(/inputs\.([a-z_]+)/g, (_, input) => JSON.stringify(context.inputs[input]))
    .replace(/github\.ref/g, JSON.stringify(context.github?.ref ?? "refs/heads/main"))
    .replace(/github\.triggering_actor/g, JSON.stringify(triggeringActor))
    .replace(/github\.actor/g, JSON.stringify(actor))
    .replace(/!cancelled\(\)/g, "true");
  return Boolean(new Function("contains", "fromJSON", `return (${js});`)(
    (haystack, needle) => (Array.isArray(haystack) ? haystack.includes(needle) : String(haystack).includes(needle)),
    (value) => JSON.parse(value),
  ));
};
const inputs = { version: "0.2.52", dry_run: false, from_run: "4242", windows_signpath: false, skip_perf: false };
const simulate = (changes = {}, tag = SOURCE, github = {}) => {
  const results = {};
  const outputs = { "generalized-tests": { tag_sha: tag } };
  for (const job of Object.keys(jobs)) {
    results[job] = evaluate(job, { inputs: { ...inputs, ...changes }, results, outputs, github }) ? "success" : "skipped";
  }
  return Object.keys(results).filter((job) => results[job] === "success");
};

test("only a validated promotion skips the platform builds and uses the source artifacts and commit", () => {
  assert.deepEqual(workflow.on.workflow_dispatch.inputs.from_run, { description: "Promote the signed artifacts of a successful dry run", type: "string", default: "" });
  assert.equal(workflow.on.workflow_dispatch.inputs.dry_run.default, true);
  assert.deepEqual(simulate(), ["generalized-tests", "publish"]);
  assert.deepEqual(simulate({}, ""), ["generalized-tests"]);
  assert.deepEqual(simulate({ dry_run: true }), ["generalized-tests"]);
  for (const github of [{ actor: "other" }, { triggering_actor: "other" }, { ref: "refs/heads/work" }]) assert.deepEqual(simulate({}, SOURCE, github), []);
  const plan = jobs["generalized-tests"].steps.find((step) => step.id === "plan");
  assert.equal(plan.env.FROM_RUN, "${{ inputs.from_run }}");
  assert.equal(plan.env.SKIP_PERF, "${{ inputs.skip_perf }}");
  assert.match(plan.run, /scripts\/release\/promote-source\.sh "\$tmp_out"[\s\S]*target_sha=.*"\$tmp_out"[\s\S]*cat "\$tmp_out" >> "\$GITHUB_OUTPUT"/);
  const downloads = jobs.publish.steps.filter((step) => step.uses?.startsWith("actions/download-artifact@"));
  assert.deepEqual(downloads.map((step) => step.with.name), artifactsRequired);
  for (const step of downloads) {
    assert.equal(step.with["run-id"], "${{ inputs.from_run || github.run_id }}");
    assert.equal(step.with["github-token"], "${{ github.token }}");
  }
  assert.equal(jobs.publish.env.TAG_SHA, "${{ needs.generalized-tests.outputs.tag_sha || github.sha }}");
  assert.match(workflowText, /git tag "v\$VERSION" "\$TAG_SHA"/);
  assert.match(workflowText, /engine-source\.sh "\$TAG_SHA"/);
});

test("fresh builds run every platform and a failed platform or performance check blocks publication", () => {
  for (const dry_run of [true, false]) {
    const fresh = { ...inputs, dry_run, from_run: "" };
    const passed = ["generalized-tests", "macos", "linux", "windows", "perf-gate"];
    assert.deepEqual(simulate(fresh, ""), [...passed, "publish"]);
    for (const name of passed) {
      const results = Object.fromEntries(passed.map((job) => [job, job === name ? "failure" : "success"]));
      assert.equal(evaluate("publish", { inputs: fresh, results, outputs: { "generalized-tests": { tag_sha: "" } } }), false);
    }
  }
});
