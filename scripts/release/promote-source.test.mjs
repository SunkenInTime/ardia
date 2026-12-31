import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, readFileSync, writeFileSync, mkdirSync, existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { test } from "node:test";
import { requirePackage } from "../lib/packages.cjs";
import "../lib/scratch-git.mjs";
import { testFolder } from "../lib/test-folder.mjs";
import { workflows } from "../ci/workflows.mjs";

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

test("a dry run pinned to an older commit is promoted from the commit it recorded, not the one it was dispatched on", () => {
  const older = "c".repeat(40);
  const result = promote({ artifacts: [...artifactsRequired, `release-source-${older}`] });
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.deepEqual(result.values, { tag_sha: older });
  assert.match(result.calls, new RegExp(`compare/${older}\\.\\.\\.${HEAD}`));
  assert.match(result.calls, new RegExp(`version\\.env\\?ref=${older}`));
  assert.match(result.calls, /select\(\.expired == false or \(\.name \| startswith\("release-source-"\)\)\)/);
  assert.doesNotMatch(result.calls, new RegExp(`(?:compare/|ref=)${SOURCE}`));
  refused({ artifacts: [...artifactsRequired, `release-source-${older}`, `release-source-${SOURCE}`] }, /didn't record one release commit/);
  refused({ artifacts: [...artifactsRequired, "release-source-main"] }, /didn't record one release commit/);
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
  const source = jobs["generalized-tests"].steps.find((step) => step.id === "source");
  assert.equal(source.env.COMMIT, "${{ inputs.commit }}");
  assert.equal(source.env.FROM_RUN, "${{ inputs.from_run }}");
  assert.equal(source.env.SKIP_PERF, "${{ inputs.skip_perf }}");
  const record = jobs["generalized-tests"].steps.find((step) => step.with?.name?.startsWith("release-source-"));
  assert.equal(record.with.name, "release-source-${{ steps.source.outputs.source_sha }}");
  assert.equal(record.if, "inputs.from_run == ''");
  for (const upload of [workflows["_os-macos"], workflows["_os-linux"], workflows["_os-windows"]].flatMap(({ jobs: built }) => Object.values(built)).flatMap(({ steps }) => steps).filter((step) => artifactsRequired.includes(step.with?.name?.replace("${{ matrix.cpu }}", "arm64")) && step.uses.startsWith("actions/upload-artifact@")))
    assert.ok(record.with["retention-days"] > upload.with["retention-days"], "the record outlives the files it describes");
  assert.equal(jobs.publish.env.TAG_SHA, "${{ needs.generalized-tests.outputs.source_sha }}");
  assert.match(workflowText, /git tag "v\$VERSION" "\$TAG_SHA"/);
  assert.match(workflowText, /engine-source\.sh "\$TAG_SHA"/);
});

const archives = join(sandbox, "archives");
mkdirSync(archives);
const ids = Object.fromEntries(artifactsRequired.map((name, index) => [name, index + 11]));
const packed = spawnSync("python3", ["-I", "-c", "import sys, zipfile\nfor pair in sys.argv[2:]:\n  name, id = pair.split('=')\n  with zipfile.ZipFile(f'{sys.argv[1]}/{id}.zip', 'w') as z: z.writestr(f'{name}.txt', name)", archives, ...Object.entries(ids).map((pair) => pair.join("="))], { encoding: "utf8" });
assert.equal(packed.status, 0, packed.stderr);

const download = ({ broken = "", listed = {} } = {}) => {
  const dir = testFolder("publish-download-");
  const [tools, temp, lists] = ["bin", "temp", "lists"].map((name) => join(dir, name));
  for (const path of [tools, temp, lists]) mkdirSync(path);
  for (const [name, id] of Object.entries(ids)) {
    const digest = createHash("sha256").update(name === broken ? "other" : readFileSync(join(archives, `${id}.zip`))).digest("hex");
    writeFileSync(join(lists, name), listed[name] ?? `${id} sha256:${digest}\n`);
  }
  const stubs = {
    gh: `echo "$2" >> "$LOG"\ncase "$2" in\n  */artifacts\?name=*) name=\${2#*name=}; cat "$LISTS/\${name%%&*}" ;;\n  */zip) id=\${2%/zip}; cat "$ARCHIVES/\${id##*/}.zip" ;;\n  *) exit 9 ;;\nesac`,
    sleep: "",
    timeout: 'shift\nexec "$@"',
    sha256sum: 'read -r digest file\n[ "$(openssl dgst -sha256 -r "$file" | cut -d " " -f 1)" = "$digest" ]',
    unzip: 'exec python3 -I -c "import sys, zipfile; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])" "$3" "$5"',
  };
  for (const [name, body] of Object.entries(stubs)) writeFileSync(join(tools, name), `#!/usr/bin/env bash\n${body}\n`, { mode: 0o755 });
  const { run } = jobs.publish.steps.find((step) => step.name === "Download the platform artifacts");
  const result = spawnSync("bash", ["-e", "-c", run], { cwd: dir, encoding: "utf8", env: { ...process.env, PATH: `${tools}:${process.env.PATH}`, LOG: join(dir, "log"), LISTS: lists, ARCHIVES: archives, RUNNER_TEMP: temp, GH_REPO: "ardia-browser/ardia", RUN_ID: "4242", VERSION: "0.2.52" } });
  return { ...result, dir, calls: readFileSync(join(dir, "log"), "utf8").trim().split("\n") };
};

test("publish downloads the five artifacts of the promoted run at once, each to its own folder", () => {
  const step = jobs.publish.steps.find(({ name }) => name === "Download the platform artifacts");
  assert.deepEqual(step.env, { GH_TOKEN: "${{ github.token }}", RUN_ID: "${{ inputs.from_run || github.run_id }}" });
  assert.equal(step.if, undefined);
  assert.equal(step["continue-on-error"], undefined);
  assert.equal(jobs.publish.env.GH_REPO, "${{ github.repository }}");
  assert.deepEqual(jobs.publish.steps.filter(({ uses }) => uses?.startsWith("actions/download-artifact@")), []);
  assert.match(step.run, /fetch "\$@" & pids\+=/, "one download never waits for another");

  const { status, stdout, stderr, dir, calls } = download();
  assert.equal(status, 0, stdout + stderr);
  const folders = { "macos-arm64": "", "macos-x64": "-x86_64", "linux-x64": "/linux", "linux-arm64": "/linux-arm64", windows: "/windows" };
  assert.deepEqual(Object.keys(folders), artifactsRequired);
  for (const [name, folder] of Object.entries(folders)) assert.equal(readFileSync(join(dir, `dist/0.2.52${folder}`, `${name}.txt`), "utf8"), name);
  assert.deepEqual(calls.sort(), Object.entries(ids).flatMap(([name, id]) => [
    `repos/ardia-browser/ardia/actions/artifacts/${id}/zip`,
    `repos/ardia-browser/ardia/actions/runs/4242/artifacts?name=${name}&per_page=100`,
  ]).sort());
});

test("publish stops when any artifact is missing or isn't the file GitHub recorded", () => {
  for (const name of artifactsRequired) {
    for (const change of [{ broken: name }, { listed: { [name]: "" } }, { listed: { [name]: "11 null\n" } }]) {
      const { status, stdout, dir } = download(change);
      assert.equal(status, 1, `${name} ${JSON.stringify(change)}`);
      assert.match(stdout, new RegExp(`::error::couldn't download and verify ${name} from run 4242`));
      assert.equal(stdout.match(/::warning::/g).length, 3);
      assert.equal(spawnSync("find", [join(dir, "dist"), "-name", `${name}.txt`], { encoding: "utf8" }).stdout, "", "nothing unverified is unpacked");
    }
  }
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
