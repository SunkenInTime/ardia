import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, globSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { test } from "node:test";
import { pathToFileURL } from "node:url";
import { chooseShards, CONVENTIONS_OWNED_TESTS, fileWeight, fillsARunner, globToRegExp, knownIssueNotices, macSkipLeftOut, macTestFiles, namedPaths, namesFile, needsMac, partitionFiles, readRootTestGlobs, scopedTestFiles, selectGlobs, shardOnePenalty, skipExpected, testUnits, testSource } from "./select-root-tests.mjs";
import { requirePackage } from "../lib/packages.cjs";
import { isAlive } from "../lib/pid.mjs";
import { STUCK } from "../lib/stuck.mjs";
import "../lib/scratch-git.mjs";

const YAML = requirePackage("yaml");

const allGlobs = readRootTestGlobs();
const fullShards = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];

test("Checks scopes a local merge and push without a PR files API or a second checkout", (t) => {
  const changes = YAML.parse(readFileSync(".github/workflows/checks.yml", "utf8")).jobs.changes;
  const { steps } = changes;
  const [checkout, green, filter, plan] = steps;
  assert.equal(changes.permissions.actions, "read");
  assert.deepEqual(steps.filter((step) => step.uses), [checkout]);
  assert.match(checkout.uses, /^actions\/checkout@/);
  assert.equal(checkout.if, undefined);
  assert.equal(checkout.with["fetch-depth"], 2);
  assert.equal(checkout.with.filter, "blob:none");
  assert.equal(checkout.with["persist-credentials"], false);
  assert.equal(green.id, "green");
  assert.equal(green.if, "github.event_name == 'push' && github.ref == 'refs/heads/main'");
  assert.equal(filter.env.BASE_SHA, "${{ steps.green.outputs.sha }}");
  assert.equal(filter.run, "node scripts/ci/select-root-tests.mjs --scope");
  assert.equal(plan.id, "shard-plan");
  assert.match(plan.if, /github.event_name == 'pull_request'.*steps.filter.outputs.repo == 'true'.*!contains.*'full-ci'/);
  const cwd = mkdtempSync(join(tmpdir(), "checks-scope-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  const greenSha = "b".repeat(40);
  for (const [answer, status, local, fetchOk, expected] of [
    [greenSha, 0, true, false, greenSha],
    [greenSha, 0, false, true, greenSha],
    [greenSha, 0, false, false, ""],
    ["", 0, true, true, ""],
    ["", 1, true, true, ""],
  ]) {
    const out = join(cwd, "green");
    writeFileSync(out, "");
    const script = [
      'gh() { echo "$*" >&2; echo "$ANSWER"; return "$STATUS"; }',
      'git() { [[ $1 == cat-file ]] && "$LOCAL"; }',
      'timeout() { "$FETCH"; }',
      green.run,
    ].join("\n");
    const looked = spawnSync("bash", ["--norc", "-eo", "pipefail", "-c", script], {
      encoding: "utf8",
      env: {
        PATH: process.env.PATH, ANSWER: answer, STATUS: String(status), LOCAL: String(local), FETCH: String(fetchOk),
        GITHUB_REPOSITORY: "o/r", GITHUB_SHA: "c".repeat(40), GITHUB_OUTPUT: out,
      },
    });
    assert.equal(looked.status, 0, looked.stderr);
    assert.match(looked.stderr, /checks\.yml\/runs\?branch=main&event=push&status=success&per_page=5/);
    assert.match(looked.stderr, /select\(\.head_sha != env\.GITHUB_SHA\)/);
    assert.equal(readFileSync(out, "utf8"), `sha=${expected}\n`);
  }
  const git = (...args) => execFileSync("git", [
    "-c", "user.name=test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false", ...args,
  ], { cwd, encoding: "utf8" }).trim();
  git("init", "-q", "-b", "base");
  function commit(path) {
    mkdirSync(dirname(join(cwd, path)), { recursive: true });
    writeFileSync(join(cwd, path), path);
    git("add", path);
    git("commit", "-qm", "fixture");
    return git("rev-parse", "HEAD");
  }
  const all = ["code", "repo", "docs", "pin", "vault", "translate", "site", "dashboard"];
  function check(name, event, expected, baseSha) {
    const { BASE_SHA: _, ...restFilterEnv } = filter.env;
    const env = {
      PATH: process.env.PATH, ...restFilterEnv, GITHUB_EVENT_NAME: name,
      GITHUB_EVENT_PATH: join(cwd, "event"), GITHUB_OUTPUT: join(cwd, "output"),
      ...(baseSha !== undefined ? { BASE_SHA: baseSha } : {}),
    };
    writeFileSync(env.GITHUB_EVENT_PATH, JSON.stringify(event));
    writeFileSync(env.GITHUB_OUTPUT, "");
    execFileSync(process.execPath, [resolve("scripts/ci/select-root-tests.mjs"), "--scope"], { cwd, env });
    const outputs = readFileSync(env.GITHUB_OUTPUT, "utf8").trim().split("\n").map((line) => line.split("="));
    assert.deepEqual(Object.fromEntries(outputs), Object.fromEntries(all.map((key) => [key, String(expected.includes(key))])));
  }
  const before = commit("apps/docs/.hidden.md");
  git("checkout", "-qb", "topic");
  git("mv", "apps/docs/.hidden.md", "removed.md");
  const sha = commit("apps/vault/nested/file.txt");
  git("checkout", "-q", "base");
  const base = commit("apps/browser/official-plugins.json");
  git("merge", "-q", "--no-edit", "topic");
  check("pull_request", { pull_request: { head: { sha } } }, ["repo", "docs", "vault"]);
  check("push", { before }, ["code", "repo", "docs", "pin", "vault"]);
  check("push", { before: base, forced: true }, all);
  check("push", { before: "0".repeat(40) }, all);
  check("workflow_dispatch", {}, all);
  check("pull_request", { pull_request: { head: { sha: base } } }, all);
  check("pull_request", { pull_request: { head: { sha }, changed_files: 3000 } }, all);
  const merge = git("rev-parse", "HEAD");
  const translate = commit("crates/ardia-app/src/translate/test.js");
  check("push", { before: merge }, ["repo", "translate"]);
  const manifest = commit("third_party/gpui/Cargo.toml");
  check("push", { before: translate }, ["repo"]);
  const vault = commit("apps/vault/nested/日本語 file");
  check("push", { before: manifest }, ["repo", "vault"]);
  commit("infra/vault/nested/日本語 file");
  check("push", { before: vault }, ["vault"]);
  check("push", { before: vault }, ["repo", "vault", "translate"], merge);
  check("push", { before: vault }, all, "");
  check("push", { before: vault, forced: true }, all, merge);
  const last = git("rev-parse", "HEAD");
  const shared = commit("packages/core/src/other.ts");
  check("push", { before: last }, ["code", "repo"]);
  commit("apps/site/src/page.astro");
  check("push", { before: shared }, ["repo", "site"]);
  const page = git("rev-parse", "HEAD");
  commit("packages/core/src/ingestKeys.ts");
  check("push", { before: page }, ["code", "repo", "site"]);
  const keys = git("rev-parse", "HEAD");
  commit("apps/site/src/data/telemetry.ts");
  check("push", { before: keys }, ["repo", "site", "dashboard"]);
  const telemetry = git("rev-parse", "HEAD");
  commit("apps/dashboard/src/router.tsx");
  check("push", { before: telemetry }, ["repo", "dashboard"]);
});

test("full runs and unavailable file lists plan ten shards", () => {
  for (const input of [
    { eventName: "push" },
    { eventName: "pull_request", fullCi: "true", changedFiles: ["apps/site/index.ts"] },
    { eventName: "pull_request", changedFiles: [".github/workflows/checks.yml"] },
    { eventName: "pull_request", changedFiles: null },
  ]) {
    const { full } = selectGlobs({ ...input, allGlobs });
    assert.equal(full, true);
    assert.deepEqual(chooseShards({ full, files: [] }), fullShards);
  }
  assert.deepEqual(chooseShards({ full: false, files: null }), fullShards);
});

test("a PR changing any file the pipefail lint scans runs that lint, wherever the file sits", () => {
  for (const file of ["scripts/engine/ci/commit-tables.sh", "engine/patches/build/env.sh", "scripts/agent/guard-git", "crates/ardia-app/resources/ubo.sh", "scripts/windows/engine/toolchain.bash"]) {
    const { full, globs } = selectGlobs({ eventName: "pull_request", allGlobs, changedFiles: [file] });
    assert.equal(full, false, file);
    assert.ok(globs.includes("scripts/lint-pipefail-readers.test.mjs"), file);
  }
  for (const file of ["scripts/engine/ci/superseded_tables.py", "crates/ardia-app/src/lib.rs", "third_party/gpui/script.sh"]) {
    const { globs } = selectGlobs({ eventName: "pull_request", allGlobs, changedFiles: [file] });
    assert.ok(!globs.includes("scripts/lint-pipefail-readers.test.mjs"), file);
  }
});

test("a scoped PR gets as many shards as its estimated seconds need, whatever its file count", () => {
  const plan = (files, penalty = 0) => chooseShards({ full: false, files, penalty }).length;
  const small = Array.from({ length: 40 }, (_, i) => `test-${i}.test.mjs`);
  assert.equal(plan([]), 1);
  assert.equal(plan(small), 1);
  const slow = ["scripts/ci/workflow-paths.test.mjs", "scripts/agent/run.test.mjs"];
  assert.equal(plan(slow), 2);
  assert.equal(plan([slow[0]]), 1);
  assert.equal(plan([slow[0]], shardOnePenalty({ RUN_DOCS: "true" })), 2);
  const agentAndRelease = globSync(["scripts/agent/*.test.mjs", "scripts/release/*.test.mjs", "scripts/ci/*.test.mjs"]);
  assert.ok(plan(agentAndRelease) >= 4, String(plan(agentAndRelease)));
  assert.deepEqual(chooseShards({ full: false, files: globSync(allGlobs) }), fullShards);
});

test("every root test lands exactly once with balanced work including shard one's extra steps", () => {
  const files = globSync(allGlobs).sort();
  assert.ok(files.length > 100);
  const units = testUnits(files);
  const weigh = (buckets, penalty) => buckets.map((bucket, index) => bucket.files.reduce((sum, unit) => sum + fileWeight(unit), index === 0 ? penalty : 0));
  for (const [env, expected] of [
    [{}, 12],
    [{ RUN_DOCS: "true" }, 48],
    [{ RUN_PIN: "true" }, 40],
    [{ RUN_DOCS: "true", RUN_PIN: "true" }, 76],
  ]) {
    const penalty = shardOnePenalty(env);
    assert.equal(penalty, expected);
    for (const size of fullShards) {
      const shards = partitionFiles(units, size, penalty);
      assert.equal(shards.length, size);
      assert.deepEqual(shards.flatMap((bucket) => bucket.files).sort(), units.toSorted());
      const weights = weigh(shards, penalty);
      assert.ok(Math.max(...weights) - Math.min(...weights) <= 1, weights.join(", "));
      const fillers = shards.map((bucket, index) => bucket.files.filter(fillsARunner).length + Number(index === 0 && penalty > 12));
      assert.ok(Math.max(...fillers) - Math.min(...fillers) <= 1, `suites that run four scenarios at once share a runner, or join shard one's docs and pin checks, as little as they can: ${fillers.join(", ")}`);
    }
    assert.deepEqual(partitionFiles(units.toReversed(), 10, penalty), partitionFiles(units, 10, penalty));
  }
  assert.ok(Math.max(...units.map(fileWeight)) <= 30, "a file longer than a shard's whole budget needs an entry in TEST_PARTS, or no shard count helps");
});

test("a split file keeps its weight and becomes every part of itself once", () => {
  const files = globSync(allGlobs).sort();
  const units = testUnits(files);
  assert.deepEqual([...new Set(units.map((unit) => unit.split("#")[0]))], files);
  const split = files.filter((file) => testUnits([file]).length > 1);
  assert.ok(split.includes("scripts/agent/run.test.mjs"));
  for (const file of split) {
    const parts = testUnits([file]);
    assert.deepEqual(parts, parts.map((_, index) => `${file}#${index + 1}/${parts.length}`));
    assert.ok(Math.abs(parts.reduce((sum, unit) => sum + fileWeight(unit), 0) - fileWeight(file)) < 1e-9);
  }
});

test("the parts of a file run each of its tests exactly once, in groups and with either import, and refuse a file with too few", (t) => {
  const cwd = mkdtempSync(join(tmpdir(), "checks-parts-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  const file = join(cwd, "a.test.mjs");
  const ran = join(cwd, "ran");
  const body = `
import { appendFileSync } from "node:fs";
const mark = (name) => () => appendFileSync(${JSON.stringify(ran)}, name + "\\n");
test.after(mark("clean-up"));
for (const name of ["a", "b", "c"]) test(name, mark(name));
describe("group", { concurrency: 2 }, () => { for (const name of ["d", "e", "f", "g"]) test(name, mark(name)); });
test("nested", async (t) => { await t.test("inner", mark("inner")); });
`;
  const { NODE_TEST_CONTEXT, ...env } = process.env;
  const run = (part) => spawnSync(process.execPath, ["--no-warnings", "--import", new URL("./root-test-part.mjs", import.meta.url).href, "--test", file], { cwd, env: { ...env, ROOT_TEST_PART: part }, encoding: "utf8" });
  for (const head of ['import test, { describe } from "node:test";', 'import { describe, test } from "node:test";']) {
    writeFileSync(file, head + body);
    writeFileSync(ran, "");
    for (const part of ["1/3", "2/3", "3/3"]) assert.equal(run(part).status, 0, part);
    const marks = readFileSync(ran, "utf8").trim().split("\n");
    assert.deepEqual(marks.filter((name) => name !== "clean-up").sort(), ["a", "b", "c", "d", "e", "f", "g", "inner"]);
    assert.equal(marks.filter((name) => name === "clean-up").length, 3, "each part cleans up after itself");
  }
  const tooFew = run("1/9");
  assert.equal(tooFew.status, 1);
  assert.match(tooFew.stdout, /registers 8 tests, too few for 9 parts/);
});

test("Checks forwards every matrix the planner can pick and falls back to ten free runners", () => {
  const { changes, repo } = YAML.parse(readFileSync(".github/workflows/checks.yml", "utf8")).jobs;
  const [, allowed, fallback] = changes.outputs.repo_shards.match(/^\$\{\{ steps\.shard-plan\.outcome == 'success' && contains\(fromJSON\('(.+?)'\), steps\.shard-plan\.outputs\.repo_shards\) && steps\.shard-plan\.outputs\.repo_shards \|\| '(.+?)' \}\}$/);
  assert.deepEqual(JSON.parse(allowed), fullShards.map((count) => JSON.stringify(fullShards.slice(0, count))));
  assert.deepEqual(JSON.parse(fallback), fullShards);
  assert.equal(repo.strategy.matrix.shard, "${{ fromJSON(needs.changes.outputs.repo_shards || '[1,2,3,4,5,6,7,8,9,10]') }}");
  const plan = changes.steps.find((step) => step.id === "shard-plan");
  assert.equal(plan.env.RUN_DOCS, "${{ steps.filter.outputs.docs }}");
  assert.equal(plan.env.RUN_PIN, "${{ steps.filter.outputs.pin }}");
  assert.equal(repo["runs-on"], "ubuntu-24.04");
  assert.equal(repo.name, "repository, vouch and stale tests (${{ matrix.shard }}/${{ strategy.job-total }})");
  const { env } = repo.steps.find((step) => step.run?.includes("node scripts/ci/select-root-tests.mjs --run"));
  assert.equal(env.SHARD, "${{ matrix.shard }}");
  assert.equal(env.SHARDS, "${{ strategy.job-total }}");
});

const rootTests = () => globSync(allGlobs).map((file) => file.replace(/\\/g, "/")).sort();
const trackedFiles = () => execFileSync("git", ["ls-files", "-z"], { encoding: "utf8", maxBuffer: 1 << 30 }).split("\0").filter(Boolean);
const CONTRACT_TEST = "scripts/ci/select-root-tests.test.mjs";
const FIXTURE_NAMES = {
  "engine/engine-key.test.mjs": [".gitignore", "README.md"],
  "packages/ardiacore/tests/engine-match.test.mjs": [".gitignore"],
  "scripts/agent/run.test.mjs": [".gitignore"],
  "scripts/agent/warm-main.test.mjs": [".gitignore"],
  "scripts/ci/linux-fixture-scope.test.mjs": ["spec/control-socket.md"],
  "scripts/ci/workflow-paths.test.mjs": ["AGENTS.md", "LICENSE", "NOTICE", "deny.toml", "pnpm-lock.yaml", "pnpm-workspace.yaml", "rustfmt.toml", "sgconfig.yml", "tsconfig.base.json", "turbo.json"],
  "scripts/ci/test-files-run.test.mjs": [".gitignore"],
  "scripts/lib/worktree-deps.test.mjs": [".gitignore", "pnpm-lock.yaml", "pnpm-workspace.yaml"],
  "scripts/release/site-version.test.mjs": ["README.md"],
};

function namedRepoFiles(testFile, source, tracked) {
  const named = namedPaths(testFile, source);
  return tracked.filter((file) => namesFile(named, file)).sort();
}

function routing(tests, sources) {
  const named = new Map(tests.map((testFile) => [testFile, namedPaths(testFile, sources.get(testFile) ?? readFileSync(testFile, "utf8"))]));
  const expand = (globs) => {
    const patterns = globs.map(globToRegExp);
    return tests.filter((testFile) => patterns.some((pattern) => pattern.test(testFile)));
  };
  return (file) => {
    const { full, globs } = selectGlobs({ eventName: "pull_request", allGlobs, changedFiles: [file], textOf: () => "" });
    return full ? tests : scopedTestFiles({ globs, allGlobs, changedFiles: [file], expand, namedPathsOf: (testFile) => named.get(testFile) });
  };
}

function checksGaps(files) {
  const { on, jobs } = YAML.parse(readFileSync(".github/workflows/checks.yml", "utf8"));
  const triggers = on.pull_request.paths.map(globToRegExp);
  const repo = JSON.parse(jobs.changes.steps.find((step) => step.id === "filter").env.FILTERS).repo.map(globToRegExp);
  return files.flatMap((file) => [
    ...(triggers.some((pattern) => pattern.test(file)) ? [] : [`${file} never starts Checks`]),
    ...(repo.some((pattern) => pattern.test(file)) ? [] : [`${file} never starts the repository job`]),
  ]);
}

function namedPathGaps(testFile, named, { tests = [testFile], sources = new Map(), fixtures = [] } = {}) {
  const route = routing(tests, sources);
  return named.flatMap((file) => [
    ...(route(file).includes(testFile) ? [] : [`${file} leaves ${testFile} out of the scoped run`]),
    ...(fixtures.includes(file) ? [] : checksGaps([file])),
  ]);
}

test("a pull request that changes a file any root test names runs that test", () => {
  const tracked = trackedFiles();
  const tests = rootTests();
  const sources = new Map(tests.map((testFile) => [testFile, testSource(testFile)]));
  assert.ok(tests.length > 150 && tests.includes("scripts/gpui-invariants.test.mjs") && tests.includes("apps/browser/src/boundaries.test.mjs"));
  const route = routing(tests, sources);
  const routes = new Map();
  const gaps = [];
  for (const testFile of tests) {
    const named = namedRepoFiles(testFile, sources.get(testFile), tracked);
    const fixtures = FIXTURE_NAMES[testFile] ?? [];
    for (const fixture of fixtures) {
      assert.ok(named.includes(fixture), `${testFile} no longer names ${fixture}, so drop it from FIXTURE_NAMES`);
      assert.notDeepEqual(checksGaps([fixture]), [], `${fixture} starts Checks now, so drop it from FIXTURE_NAMES`);
    }
    for (const file of named) {
      if (!routes.has(file)) routes.set(file, route(file));
      if (!routes.get(file).includes(testFile)) gaps.push(`${file} leaves ${testFile} out of the scoped run`);
    }
    if (testFile === CONTRACT_TEST) continue;
    gaps.push(...checksGaps(named.filter((file) => !fixtures.includes(file))).map((gap) => `${gap} though ${testFile} reads it`));
  }
  for (const [testFile, path] of [
    ["scripts/gpui-invariants.test.mjs", ".github/land/gate.cjs"],
    ["scripts/gpui-invariants.test.mjs", "tools/lint-rules/design-system.cjs"],
    ["scripts/gpui-invariants.test.mjs", "scripts/gpui-invariants-baseline.json"],
    ["scripts/engine/op-coverage.test.mjs", "spec/engine/desktop-tab-ops.json"],
    ["scripts/release/preflight.test.mjs", "apps/browser/official-plugins.json"],
    ["scripts/windows/engine/tests/launch_features.test.mjs", "crates/ardia-engine/src/page_script.js"],
  ]) {
    assert.ok(namedRepoFiles(testFile, sources.get(testFile), tracked).includes(path), `${testFile} still names ${path}`);
  }
  assert.deepEqual(gaps, []);
});

test("a pull request that changes a root test or one of its checks runs this contract", () => {
  const checks = globSync("scripts/gpui-invariants/*.mjs").map((file) => file.replace(/\\/g, "/"));
  assert.ok(checks.includes("scripts/gpui-invariants/plugin-watch-short-reads.mjs"));
  const picks = (file) => {
    const { full, globs } = selectGlobs({ eventName: "pull_request", allGlobs, changedFiles: [file] });
    return full || globs.includes(CONTRACT_TEST);
  };
  assert.deepEqual([...rootTests(), ...checks, "scripts/gpui-invariants/new.mjs"].filter((file) => !picks(file)), []);
  assert.ok(!picks("scripts/gpui-checks.sh") && !picks("crates/ardia-ui/src/lib.rs"));
});

function scannedFiles(source, tracked) {
  const corpus = source.match(/const corpusPaths = tracked\(([^)]*)\)\s*\.filter\(\(path\) => \/(.+?)\/\.test\(path\)/);
  const appKit = source.match(/"ls-files", "-z", "--", ((?:"\*\.\w+",?\s*)+)\]/);
  assert.ok(corpus && appKit, "scripts/gpui-invariants.test.mjs no longer scans the pub item corpus or AppKit sources the way this contract reads them");
  const roots = [...corpus[1].matchAll(/"([^"]+)"/g)].map(([, root]) => root);
  const corpusExtension = new RegExp(corpus[2]);
  const appKitExtensions = [...appKit[1].matchAll(/"\*(\.\w+)"/g)].map(([, extension]) => extension);
  return tracked.filter((file) => (roots.some((root) => file.startsWith(`${root}/`)) && corpusExtension.test(file))
    || appKitExtensions.some((extension) => file.endsWith(extension)));
}

test("a pull request that changes a file gpui-invariants scans without naming runs it", () => {
  const testFile = "scripts/gpui-invariants.test.mjs";
  const tracked = trackedFiles();
  const scanned = scannedFiles(readFileSync(testFile, "utf8"), tracked);
  for (const prefix of [["apps", "iphone"], ["apps", "android"], ["apps", "dashboard"], ["packages", "core"], ["scripts", "agent"], ["extras", "plugins"]].map(([top, folder]) => `${top}/${folder}/`)) {
    assert.ok(scanned.some((file) => file.startsWith(prefix)), `${testFile} still scans ${prefix}`);
  }
  const gaps = [];
  for (const file of scanned) {
    const { full, globs } = selectGlobs({ eventName: "pull_request", allGlobs, changedFiles: [file] });
    if (!full && !globs.includes(testFile)) gaps.push(`${file} leaves ${testFile} out of the scoped run`);
  }
  gaps.push(...checksGaps(scanned).map((gap) => `${gap} though ${testFile} scans it`));
  assert.deepEqual(gaps, []);
});

test("a pull request that changes any PowerShell script runs the check that a process's path is read once (#19146)", () => {
  const scripts = trackedFiles().filter((file) => file.endsWith(".ps1"));
  assert.ok(scripts.includes("scripts/windows/keep-in-front.ps1") && scripts.some((file) => file.startsWith("scripts/test-lab/")));
  assert.deepEqual([...scripts, "scripts/agent/new.ps1", "tools/new.psm1"].filter((file) => !picksFor(file)("scripts/gpui-invariants.test.mjs")), []);
});

test("a pull request that changes anything the privacy host scan reads runs it", () => {
  const scan = readFileSync("scripts/privacy-endpoints.test.mjs", "utf8").match(/const SCANNED = \[([\s\S]*?)\];/)[1];
  const roots = [...scan.matchAll(/"([^"]+)"/g)].map((match) => match[1]);
  assert.ok(roots.length > 5);
  for (const file of ["spec/privacy.md", ...roots.map((root) => (root.endsWith(".json") ? root : `${root}/src/new.rs`))]) {
    const { full, globs } = selectGlobs({ eventName: "pull_request", fullCi: "", allGlobs: readRootTestGlobs(), changedFiles: [file] });
    assert.ok(full || globs.includes("scripts/privacy-endpoints.test.mjs"), file);
  }
});

test("a pull request that changes any script the entry guard scan reads runs it", () => {
  const testFile = "scripts/lib/entry-guards.test.mjs";
  const scan = readFileSync(testFile, "utf8").match(/"ls-files", "-z", ([^\]]*)\]/)[1];
  const extensions = [...scan.matchAll(/"\*(\.\w+)"/g)].map(([, extension]) => extension);
  assert.ok(extensions.length >= 5);
  for (const folder of ["scripts/release", "scripts/agent", "scripts/benchmarks", "apps/dashboard/src", "apps/docs/scripts", "extras"]) {
    for (const extension of extensions) {
      const file = `${folder}/new${extension}`;
      const { full, globs } = selectGlobs({ eventName: "pull_request", allGlobs, changedFiles: [file] });
      assert.ok(full || globs.includes(testFile), file);
    }
  }
});

test("a pull request that changes any Python script runs the thread pool scan", () => {
  for (const file of ["scripts/linux/new.py", "scripts/release/new.py", "apps/dashboard/pipeline/new.py", "scripts/agent/film-gnome", "scripts/engine/ci/bin/timeout"]) {
    const { full, globs } = selectGlobs({ eventName: "pull_request", allGlobs: [], changedFiles: [file] });
    assert.ok(full || globs.includes("scripts/python-pools.test.mjs"), file);
  }
  assert.ok(!selectGlobs({ eventName: "pull_request", allGlobs: [], changedFiles: ["scripts/linux/smoke-gpui.mjs"] }).globs.includes("scripts/python-pools.test.mjs"));
});

test("a pull request that changes any script the hello scan reads runs it", () => {
  const testFile = "scripts/lib/control-start.test.mjs";
  const scan = new RegExp(readFileSync(testFile, "utf8").match(/filter\(\(path\) => \/(.*?)\/\.test\(path\)/)[1]);
  const scanned = trackedFiles().filter((file) => file.startsWith("scripts/") && scan.test(file));
  assert.ok(scanned.length > 100 && scanned.some((file) => file.endsWith(".ps1")) && scanned.some((file) => file.startsWith("scripts/agent/")));
  for (const file of scanned) {
    const { full, globs } = selectGlobs({ eventName: "pull_request", allGlobs, changedFiles: [file] });
    assert.ok(full || globs.includes(testFile), file);
  }
});

test("a pull request that changes any script the process group scan reads runs it", () => {
  const testFile = "scripts/lib/end-group.test.mjs";
  const scan = new RegExp(readFileSync(testFile, "utf8").match(/filter\(\(file\) => \/(.*?)\/\.test\(file\)\)\.filter/)[1]);
  const scanned = trackedFiles().filter((file) => file.startsWith("scripts/") && scan.test(file));
  for (const file of ["scripts/agent/repeat-check.test.mjs", "scripts/agent/run", "scripts/linux/package.py"]) assert.ok(scanned.includes(file), file);
  for (const file of scanned) {
    const { full, globs } = selectGlobs({ eventName: "pull_request", allGlobs, changedFiles: [file] });
    assert.ok(full || globs.includes(testFile), file);
  }
});

const picksFor = (file, textOf) => {
  const { full, globs } = selectGlobs({ eventName: "pull_request", allGlobs, changedFiles: [file], textOf });
  return (testFile) => full || globs.some((glob) => globToRegExp(glob).test(testFile));
};
const listedBy = (source) => [...source.matchAll(/"ls-files",(?: "-z",)?(?: "--",)? ((?:"[^"]+"(?:, )?)+)\]/g)]
  .flatMap(([, specs]) => execFileSync("git", ["ls-files", "-z", "--", ...JSON.parse(`[${specs}]`)], { encoding: "utf8", maxBuffer: 1 << 30 }).split("\0").filter(Boolean));

test("a pull request that changes any file these scans read runs them", () => {
  const python = String.raw`file.endsWith(".py") || (/(^|\/)[^./]+$/.test(file) && /^#!.*python/.test(readFileSync(join(root, file), "utf8")))`;
  const everything = () => true;
  const matching = (pattern) => (source) => {
    const [, scan] = source.match(pattern);
    return (file) => new RegExp(scan).test(file);
  };
  for (const [testFile, narrow, samples] of [
    ["scripts/lib/ci-status-watchers.test.mjs", () => everything, ["scripts/agent/ci-status-fixtures.mjs", "scripts/linux/reauth-check.test.mjs"]],
    ["scripts/lib/scratch-git.test.mjs", () => everything, ["apps/browser/src/conventions.test.mjs", "scripts/windows/engine/prebuilt_test.py", "engine/patches/build/tests/test_platform_tooling.py"]],
    ["scripts/lib/packages.test.mjs", matching(/tracked\.filter\(\(name\) => \/(.+?)\/\.test\(name\)/), ["engine/engine-key.test.mjs", ".github/land/gate.cjs", "scripts/linux/smoke-gpui.mjs"]],
    ["scripts/linux/reauth-check.test.mjs", () => everything, ["scripts/password-edit-check.mjs", "scripts/agent/warm-main-lib.mjs"]],
    ["scripts/release-notes-paths.test.mjs", matching(/filter\(\(file\) => \/(.+?)\/\.test\(file\)/), ["scripts/linux/package.py", ".github/workflows/kani.yml", ".agents/skills/release/scripts/channel-test.sh"]],
    ["scripts/engine/fetch-ci-engine.test.mjs", (source) => {
      assert.ok(source.includes(python), "the Python scan reads other files now, so match runsPython to it");
      return (file) => file.endsWith(".py") || (/(^|\/)[^./]+$/.test(file) && statSync(file, { throwIfNoEntry: false })?.isFile() && /^#!.*python/.test(readFileSync(file, "utf8")));
    }, ["scripts/linux/package.py", "scripts/engine/ci/bin/timeout", "crates/ardia-web-demo/"]],
  ]) {
    const source = readFileSync(testFile, "utf8");
    const scanned = listedBy(source).filter(narrow(source));
    for (const sample of samples) assert.ok(scanned.some((file) => file.startsWith(sample)), `${testFile} still scans ${sample}`);
    assert.deepEqual(scanned.filter((file) => !picksFor(file)(testFile)), [], `these leave ${testFile} out of the scoped run`);
  }
});

test("a pull request runs the scans that list folders or search text, and leaves out the ones it can't break", () => {
  const phrase = (...words) => words.join(" ");
  for (const [testFile, file, text] of [
    ["scripts/lib/git-fetch.test.mjs", "scripts/agent/film-gnome"],
    ["scripts/symbols/build-versions.test.mjs", "scripts/linux/new.mjs"],
    ["scripts/symbols/build-versions.test.mjs", "apps/dashboard/src/new.tsx"],
    ["scripts/ci/app-types.test.mjs", "apps/site/src/pages/new.astro"],
    ["scripts/ci/app-types.test.mjs", "apps/dashboard/new.ts"],
    ["scripts/agent/run.test.mjs", "scripts/linux/new.sh", phrase("gh", "auth", "status")],
    ["scripts/agent/run.test.mjs", "engine/new.sh", phrase("gh", "auth", "status")],
    ["scripts/ci/metal-toolchain.test.mjs", "scripts/release/new.sh", phrase("xcodebuild", "-downloadComponent", "MetalToolchain")],
    ["scripts/lib/cargo-path.test.mjs", "apps/iphone/scripts/new", 'PATH="$HOME/.cargo/bin:$PATH"'],
    ["scripts/lib/cargo-path.test.mjs", "scripts/windows/new.ps1", '$env:USERPROFILE\\.cargo\\bin'],
    ["scripts/lib/cargo-path.test.mjs", "packages/core-rs/scripts/new.sh", 'rustup target add "$target"'],
    ["scripts/release/sparkle-key.test.mjs", "crates/ardia-app/build.rs", ["sign", "update"].join("_")],
  ]) {
    assert.ok(picksFor(file, () => text ?? "")(testFile), `${file} runs ${testFile}`);
    if (text) assert.ok(!picksFor(file, () => "")(testFile), `${file} without that text leaves out ${testFile}`);
  }
  const scans = ["lib/ci-status-watchers", "lib/scratch-git", "lib/packages", "linux/reauth-check", "release-notes-paths", "engine/fetch-ci-engine", "lib/git-fetch", "symbols/build-versions", "ci/app-types", "agent/run", "ci/metal-toolchain", "lib/cargo-path", "release/sparkle-key"].map((name) => `scripts/${name}.test.mjs`);
  for (const file of ["crates/ardia-ui/src/lib.rs", "crates/ardia-app/Cargo.toml", "third_party/gpui/gpui/src/window.rs", "apps/iphone/App/New.swift", "apps/android/app/src/main/New.kt"]) {
    assert.deepEqual(scans.filter(picksFor(file, () => "")), [], file);
  }
  const sparkle = "scripts/release/sparkle-key.test.mjs";
  const tool = ["sign", "update"].join("_");
  const [, spec] = readFileSync(sparkle, "utf8").match(/"--", "\.", ([^\]]+)\]/);
  const leftOut = [...spec.matchAll(/":!\*(\.\w+)"/g)].map(([, extension]) => extension);
  assert.ok(leftOut.includes(".md") && leftOut.includes(".mp4"));
  const files = (extensions) => extensions.map((extension) => `apps/dashboard/src/new${extension}`);
  assert.deepEqual(files([...leftOut, ".pdf", ".zip", ".jpeg", ".woff2", ".ts"]).filter((file) => picksFor(file, () => tool)(sparkle)), files([".pdf", ".zip", ".jpeg", ".woff2", ".ts"]), "the selector leaves out only the kinds of file the Sparkle scan does");
  for (const [text, picked] of [[`${"x".repeat(7999)}\0${tool}`, false], [`${"x".repeat(8000)}\0${tool}`, true]]) {
    assert.equal(picksFor("apps/dashboard/src/new.pdf", () => text)(sparkle), picked, "git grep -I calls a file binary when its first 8000 bytes hold a NUL");
  }
  const python = "scripts/engine/fetch-ci-engine.test.mjs";
  assert.ok(!picksFor("scripts/agent/new", () => "#!/usr/bin/env node\n")(python) && !picksFor("scripts/linux/new.mjs", () => "")(python) && !picksFor("third_party/gpui/new.py")(python));
  assert.ok(picksFor("scripts/agent/new", () => "#!/usr/bin/env python3\n")(python) && picksFor("scripts/agent/new", () => null)(python));
});

test("the plan counts the tests picked by a changed file's text though its checkout leaves that file out", (t) => {
  const box = mkdtempSync(join(tmpdir(), "checks-plan-text-"));
  t.after(() => rmSync(box, { recursive: true, force: true }));
  const full = join(box, "full");
  const git = (cwd, ...args) => execFileSync("git", ["-c", "user.name=test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false", ...args], { cwd, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }).trim();
  const write = (path, text) => {
    mkdirSync(dirname(join(full, path)), { recursive: true });
    writeFileSync(join(full, path), text);
  };
  mkdirSync(full);
  git(full, "init", "-q", "-b", "base");
  git(full, "config", "uploadpack.allowFilter", "true");
  git(full, "config", "uploadpack.allowAnySHA1InWant", "true");
  write("package.json", JSON.stringify({ scripts: { "test:root": 'node --test "scripts/**/*.test.mjs"' } }));
  const [python, cargo, signedIn, sparkle] = ["engine/fetch-ci-engine", "lib/cargo-path", "agent/run", "release/sparkle-key"].map((name) => `scripts/${name}.test.mjs`);
  for (const testFile of [python, cargo, signedIn, sparkle]) write(testFile, 'import { test } from "node:test"; for (let n = 0; n < 6; n++) test(`ok ${n}`, () => {});');
  write("infra/docs/gone", "#!/usr/bin/env python3\n");
  git(full, "add", ".");
  git(full, "commit", "-qm", "base");
  const plans = (changed, { offline = false } = {}) => {
    git(full, "checkout", "-q", "-B", "topic", "base");
    for (const [path, text] of Object.entries(changed)) {
      if (text === null) rmSync(join(full, path));
      else if (text.target) symlinkSync(text.target, join(full, path));
      else write(path, text);
    }
    git(full, "add", "-A");
    git(full, "commit", "-qm", "change");
    const head = git(full, "rev-parse", "HEAD");
    git(full, "checkout", "-q", "-B", "merge", "base");
    git(full, "merge", "-q", "--no-ff", "--no-edit", "topic");
    const sparse = mkdtempSync(join(box, "sparse-"));
    git(box, "clone", "-q", "--no-checkout", "--filter=blob:none", "--depth=2", "--branch=merge", pathToFileURL(full).href, sparse);
    git(sparse, "sparse-checkout", "set", "--no-cone", "/package.json", "/scripts/**/*.test.mjs");
    git(sparse, "checkout", "-q", "merge");
    for (const [path, text] of Object.entries(changed)) if (text !== null) assert.ok(!existsSync(join(sparse, path)), `${path} is left out of the checkout`);
    if (offline) git(sparse, "remote", "set-url", "origin", pathToFileURL(join(box, "nowhere")).href);
    const event = join(box, "event");
    writeFileSync(event, JSON.stringify({ pull_request: { head: { sha: head } } }));
    const run = (cwd, mode, env = {}) => execFileSync(process.execPath, [resolve("scripts/ci/select-root-tests.mjs"), mode], {
      cwd, encoding: "utf8", env: { PATH: process.env.PATH, EVENT_NAME: "pull_request", GITHUB_EVENT_NAME: "pull_request", GITHUB_EVENT_PATH: event, RUN_DOCS: "", RUN_PIN: "", ...env },
    });
    const plan = run(sparse, "--plan");
    const ran = [...run(full, "--run", { SHARD: "1", SHARDS: "1" }).matchAll(/^PASS (\S+)/gm)].map(([, file]) => file);
    const fetched = (path) => spawnSync("git", ["cat-file", "-e", git(full, "rev-parse", `merge:${path}`)], { cwd: sparse, env: { ...process.env, GIT_NO_LAZY_FETCH: "1" } }).status === 0;
    return { plan, planInFull: run(full, "--plan"), ran: [...new Set(ran)].sort(), fetched };
  };
  const planned = (count, shards) => `Planned root tests: full=false files=${count} shards=${JSON.stringify(shards)}\n`;
  const picked = plans({
    "scripts/windows/new.ps1": '$env:USERPROFILE\\.cargo\\bin\n',
    "infra/docs/new": "#!/usr/bin/env python3\n",
    "engine/new.sh": `${["gh", "auth", "status"].join(" ")}\n`,
    "apps/docs/new.md": "text no scan reads\n",
  });
  assert.deepEqual(picked.ran, [signedIn, python, cargo].sort());
  assert.deepEqual([picked.plan, picked.planInFull], [planned(3, [1, 2]), planned(3, [1, 2])]);
  assert.ok(picked.fetched("scripts/windows/new.ps1") && !picked.fetched("apps/docs/new.md"), "only a file some scan may read is fetched");
  const plain = plans({ "scripts/windows/new.ps1": "Get-Date\n", "infra/docs/new": "#!/bin/sh\n" });
  assert.deepEqual([plain.plan, plain.planInFull, plain.ran], [planned(0, [1]), planned(0, [1]), []]);
  const deleted = plans({ "infra/docs/gone": null, "infra/docs/new": "#!/bin/sh\n" });
  assert.deepEqual([deleted.plan, deleted.planInFull, deleted.ran], [planned(1, [1]), planned(1, [1]), [python]]);
  const linked = plans({ "infra/docs/new": { target: "gone" } });
  assert.deepEqual([linked.plan, linked.planInFull, linked.ran], [planned(3, [1, 2]), planned(1, [1]), [python]], "a link counts as unreadable, never as the path it holds");
  const offline = plans({ "scripts/windows/new.ps1": "Get-Date\n" }, { offline: true });
  assert.deepEqual([offline.plan, offline.planInFull], [planned(3, [1]), planned(0, [1])], "a file that can't be read counts as one its scans may fail on");
});

test("the named-path contract reads literal, relative and folder paths and flags each gap", () => {
  const testFile = "scripts/gpui-invariants.test.mjs";
  const tracked = ["assets/brand/ardia/source/app-icon.svg", "apps/site/src/assets/app-icon.svg", "scripts/a-baseline.json", "spec/x/one.md", "spec/x/two.md", "spec/y.md", "notes/b.txt", "README.md"];
  const source = 'read("assets/brand/ardia/source/app-icon.svg"); read(`apps/site/src/assets/app-icon.svg`); import x from "./a-baseline.json"; files(\'spec/x\'); read(`${dir}/y.md`); "spec/*.md"; "README.md"; "notes"';
  assert.deepEqual(namedRepoFiles(testFile, source, tracked), [
    "README.md", "apps/site/src/assets/app-icon.svg", "assets/brand/ardia/source/app-icon.svg", "scripts/a-baseline.json", "spec/x/one.md", "spec/x/two.md",
  ]);
  assert.deepEqual(namedPathGaps(testFile, ["assets/brand/ardia/source/app-icon.svg", "apps/site/src/assets/app-icon.svg"]), []);
  assert.deepEqual(namedPathGaps(testFile, ["apps/iphone/Ardia/App.swift", "notes/b.txt", "README.md"], { fixtures: ["README.md"] }), [
    "notes/b.txt never starts Checks",
    "notes/b.txt never starts the repository job",
  ]);
  const opCoverage = "scripts/engine/op-coverage.test.mjs";
  const sources = new Map([[opCoverage, 'readFileSync("spec/engine/desktop-tab-ops.json"); scan("scripts/windows/engine/src/ardia/win")']]);
  assert.deepEqual(namedPathGaps(opCoverage, ["spec/engine/desktop-tab-ops.json", "scripts/windows/engine/src/ardia/win/tab.cc"], { sources }), []);
  assert.deepEqual(namedPathGaps(opCoverage, ["spec/engine/desktop-tab-ops.json"], { sources: new Map([[opCoverage, ""]]) }), [
    `spec/engine/desktop-tab-ops.json leaves ${opCoverage} out of the scoped run`,
  ]);
  assert.equal(namesFile(new Set(["spec"]), "spec/engine/build.md"), false);
  assert.equal(namesFile(new Set(["spec/engine"]), "spec/engine/build.md"), true);
  assert.equal(namesFile(new Set(["spec/engine/build"]), "spec/engine/build.md"), false);
});

test("the gpui-invariants scan contract follows the test's own corpus roots and extensions", () => {
  const tracked = ["apps/iphone/App.swift", "apps/iphone/logo.png", "infra/tool.swift", "infra/x.ts", "crates/a/src/lib.rs", "spec/x.md"];
  const source = 'const corpusPaths = tracked("crates", "apps")\n    .filter((path) => /\\.(?:rs|swift)$/.test(path) && ok);\nexecFileSync("git", ["ls-files", "-z", "--", "*.rs", "*.swift"])';
  assert.deepEqual(scannedFiles(source, tracked), ["apps/iphone/App.swift", "infra/tool.swift", "crates/a/src/lib.rs"]);
});

test("Checks plans scoped shards from the same test sources the run reads", () => {
  const { steps } = YAML.parse(readFileSync(".github/workflows/checks.yml", "utf8")).jobs.changes;
  const sparse = steps[0].with["sparse-checkout"].trim().split("\n");
  for (const glob of allGlobs) assert.ok(sparse.includes(`/${glob}`), `the which-checks-run checkout leaves out ${glob}, so --plan cannot read those tests`);
});

test("a check in its own file counts for the test that runs it", () => {
  const testFile = "scripts/gpui-invariants.test.mjs";
  const checks = globSync("scripts/gpui-invariants/*.mjs").map((file) => file.replace(/\\/g, "/"));
  assert.ok(checks.length > 0);
  const named = namedPaths(testFile, testSource(testFile));
  const macSource = `${testSource(testFile)}\nprocess.platform === ${JSON.stringify("darwin")}`;
  for (const check of checks) {
    assert.ok(named.has(check), `a change to ${check} doesn't run it`);
    assert.deepEqual(macTestFiles({ changedFiles: [check], sources: new Map([[testFile, macSource]]) }), [testFile], `a change to ${check} doesn't run it on the Mac`);
  }
  assert.ok(named.has("scripts/lib/gpui-source.mjs") && !named.has("lib/gpui-source.mjs"), "a path in a check is relative to the check's own folder");
  assert.match(readFileSync("scripts/ci/select-root-tests.mjs", "utf8"), /macSkipLeftOut\(file, testSource\(file\), reason\)/);
  assert.equal(testSource("scripts/gpui-checks.test.mjs"), readFileSync("scripts/gpui-checks.test.mjs", "utf8"));
  const { steps } = YAML.parse(readFileSync(".github/workflows/checks.yml", "utf8")).jobs.changes;
  assert.ok(steps[0].with["sparse-checkout"].split("\n").includes("/scripts/gpui-invariants/*.mjs"), "the job that plans the shards can't read those checks");
});

test("--run adds the root tests that name a changed path and only those", (t) => {
  const cwd = mkdtempSync(join(tmpdir(), "checks-named-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  const git = (...args) => execFileSync("git", [
    "-c", "user.name=test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false", ...args,
  ], { cwd, encoding: "utf8" }).trim();
  const write = (path, text) => {
    mkdirSync(dirname(join(cwd, path)), { recursive: true });
    writeFileSync(join(cwd, path), text);
  };
  git("init", "-q", "-b", "base");
  write("package.json", JSON.stringify({ scripts: { "test:root": 'node --test "scripts/**/*.test.mjs"' } }));
  write("spec/engine/desktop-tab-ops.json", "{}");
  write("spec/engine/unread.json", "{}");
  const pass = 'import { test } from "node:test"; test("ok", () => {});';
  write("scripts/engine/op-coverage.test.mjs", `const spec = "spec/engine/desktop-tab-ops.json";\n${pass}`);
  write("scripts/agent/other.test.mjs", `const spec = "spec/engine/other.json";\n${pass}`);
  git("add", ".");
  git("commit", "-qm", "base");
  git("checkout", "-qb", "topic");
  const run = (changed) => {
    git("checkout", "-q", "-B", "topic", "base");
    write(changed, `{"v":${Date.now()}}`);
    git("commit", "-qam", "change");
    const head = git("rev-parse", "HEAD");
    git("checkout", "-q", "base");
    git("checkout", "-q", "-B", "merge");
    git("merge", "-q", "--no-ff", "--no-edit", "topic");
    const env = {
      PATH: process.env.PATH, EVENT_NAME: "pull_request", GITHUB_EVENT_NAME: "pull_request",
      GITHUB_EVENT_PATH: join(cwd, ".event"), GITHUB_OUTPUT: join(cwd, ".output"), SHARD: "1", SHARDS: "1",
    };
    writeFileSync(env.GITHUB_EVENT_PATH, JSON.stringify({ pull_request: { head: { sha: head } } }));
    writeFileSync(env.GITHUB_OUTPUT, "");
    const script = resolve("scripts/ci/select-root-tests.mjs");
    const plan = execFileSync(process.execPath, [script, "--plan"], { cwd, env, encoding: "utf8" });
    const output = execFileSync(process.execPath, [script, "--run"], { cwd, env, encoding: "utf8" });
    return { plan, ran: [...output.matchAll(/^PASS (\S+)/gm)].map(([, file]) => file) };
  };
  assert.deepEqual(run("spec/engine/desktop-tab-ops.json"), {
    plan: "Planned root tests: full=false files=1 shards=[1]\n",
    ran: ["scripts/engine/op-coverage.test.mjs"],
  });
  assert.deepEqual(run("spec/engine/unread.json").ran, []);
});

test("--run prints every skipped test, and in CI fails on one that skips for a reason nobody listed", (t) => {
  const cwd = mkdtempSync(join(tmpdir(), "checks-skips-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  writeFileSync(join(cwd, "package.json"), JSON.stringify({ scripts: { "test:root": 'node --test "*.test.mjs"' } }));
  const run = (skip, env = {}, name = "held back") => {
    writeFileSync(join(cwd, "a.test.mjs"), `import { describe, test } from "node:test"; test("ran", () => {}); describe("group", () => { test(${JSON.stringify(name)}, { skip: ${JSON.stringify(skip)} }, () => {}); });`);
    const { status, stdout, stderr } = spawnSync(process.execPath, [resolve("scripts/ci/select-root-tests.mjs"), "--run"], { cwd, env: { PATH: process.env.PATH, ...env }, encoding: "utf8" });
    return { status, printed: stdout.match(/^  SKIP .*$/m)?.[0], error: stderr.match(/^::error .*$/m)?.[0] ?? "" };
  };
  assert.deepEqual(run("no browser"), { status: 0, printed: "  SKIP held back: no browser", error: "" });
  const inCi = run("no browser", { CI: "true" });
  assert.equal(inCi.status, 1);
  assert.match(inCi.error, /file=a\.test\.mjs::"held back" didn't run in CI: no browser/);
  assert.equal(run(true, { CI: "true" }).status, 1, "a skip without a reason fails too");
  assert.equal(run("no v* tags in this clone", { CI: "true" }).status, 0);
  for (const [name, reason] of [["held back", "download failed (1ms) # needs lld-link"], ["case (1ms) # needs codesign", "download failed"]]) {
    const { status, printed } = run(reason, { CI: "true" }, name);
    assert.deepEqual({ status, printed }, { status: 1, printed: `  SKIP ${name}: ${reason}` });
  }
  assert.equal(skipExpected("needs a browser. Download failed (the Linux workflow installs them)", "linux"), false);
  assert.equal(skipExpected("needs codesign", "linux"), true);
  assert.equal(skipExpected("needs codesign", "darwin"), false, "a Mac has it");
  assert.equal(skipExpected("needs Linux and its X server", "darwin"), true);
  assert.equal(skipExpected("needs Linux and its X server", "win32"), true);
  assert.equal(skipExpected("needs Linux and its X server", "linux"), false, "Linux has it");
  assert.equal(skipExpected("needs Xvfb", "linux"), false, "a Linux job without it stops running the test unnoticed");
  assert.equal(skipExpected("needs a Mac, whose host features it compares, with cargo and a filled registry cache", "darwin"), true, "no job fills that cache");
});

const untilExec = (command) => `(until ps -o args= -p $$ | grep -q "^${command}"; do sleep 0.02; done; : > ready) & exec ${command}`;

function hangingRun(t, name, source, run = ["--run"]) {
  const cwd = mkdtempSync(join(tmpdir(), "checks-hang-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  writeFileSync(join(cwd, "package.json"), JSON.stringify({ scripts: { "test:root": 'node --test "*.test.mjs"' } }));
  writeFileSync(join(cwd, `${name}.test.mjs`), source);
  const env = { PATH: process.env.PATH, ROOT_TEST_FILE_TIMEOUT_MS: "100", ROOT_TEST_FILE_TIMEOUT_STARTS_WITH: join(cwd, "ready") };
  return { cwd, ...spawnSync(process.execPath, [resolve("scripts/ci/select-root-tests.mjs"), ...run], { cwd, env, encoding: "utf8", timeout: STUCK }) };
}

test("a hung test is named in a run of listed files too (#19050)", (t) => {
  const { status, stderr } = hangingRun(t, "stuck", `import { spawnSync } from "node:child_process"; import { test } from "node:test"; test("ends", () => {}); test("stuck", () => { spawnSync("sh", ["-c", ${JSON.stringify(untilExec("sleep 604"))}]); });`, ["--files", "stuck.test.mjs"]);
  assert.equal(status, 1);
  assert.match(stderr, /stuck\.test\.mjs didn't finish within 0\.1 s, so it was stopped/);
  assert.match(stderr, /Still running: "stuck" \(1 finished\)/);
  assert.match(stderr, /\n      \d+ \S+ sleep 604\n/);
  assert.match(stderr, /Failed files: stuck\.test\.mjs/);
});

test("Conventions stops a test that hangs well before its step runs out of time (#19050)", () => {
  const { steps } = YAML.parse(readFileSync(".github/workflows/conventions.yml", "utf8")).jobs.conventions;
  const step = steps.find(({ name }) => name?.startsWith("Repository conventions"));
  const limit = Number(step.run.match(/^limit=(\d+)$/m)[1]);
  assert.ok(limit * 2 <= step["timeout-minutes"] * 60, `${limit} s leaves time to say what hangs`);
  assert.match(step.run, /ROOT_TEST_FILE_TIMEOUT_MS="\$\{limit\}000" node scripts\/ci\/select-root-tests\.mjs --files \\\n/);
  const started = step.run.split("\n").filter((line) => /\b(?:node|python3)\b.*&\s*$/.test(line));
  assert.equal(started.length, 2);
  for (const line of started) assert.match(line, /^timeout -k 5 "\$limit" /, line);
  assert.doesNotMatch(step.run, /node [^\n]*--test\b/, "node --test prints nothing about a file that hangs");
});

test("a test file that hangs is stopped and named", (t) => {
  const { cwd, status, stderr } = hangingRun(t, "hangs", 'import { writeFileSync } from "node:fs"; import { test } from "node:test"; writeFileSync("pid", String(process.pid)); test("ends", () => {}); test("hangs", () => { writeFileSync("ready", ""); return new Promise(() => setInterval(() => {}, 1000)); });');
  assert.equal(status, 1);
  assert.match(stderr, /FAIL hangs\.test\.mjs .*signal=SIGKILL/);
  assert.match(stderr, /hangs\.test\.mjs didn't finish within 0\.1 s, so it was stopped/);
  assert.match(stderr, /Still running: "hangs" \(1 finished\)/);
  assert.match(stderr, /\n  \d+ \S+ \S*node .*hangs\.test\.mjs\n    \d+ \S+ \S*node .*hangs\.test\.mjs\n/);
  assert.match(stderr, /Failed files: hangs\.test\.mjs/);
  assert.equal(isAlive(Number(readFileSync(join(cwd, "pid"), "utf8"))), false, "the hung test itself is stopped too");
});

test("a test file that hangs while it loads says so and shows the command it waits for", (t) => {
  const { status, stderr } = hangingRun(t, "loads", `import { spawnSync } from "node:child_process"; import { test } from "node:test"; spawnSync("sh", ["-c", ${JSON.stringify(untilExec("sleep 601"))}]); test("never starts", () => {});`);
  assert.equal(status, 1);
  assert.match(stderr, /No test had started, so the file itself hangs while it loads \(0 finished\)/);
  assert.match(stderr, /\n      \d+ \S+ sleep 601\n/);
});

test("a test that blocks its whole process is still named, with the command it waits for", (t) => {
  const { status, stderr } = hangingRun(t, "blocks", `import { spawnSync } from "node:child_process"; import { test } from "node:test"; test("ends", () => {}); test("blocks", () => { spawnSync("sh", ["-c", ${JSON.stringify(untilExec("sleep 602"))}]); }); test("never starts", () => {});`);
  assert.equal(status, 1);
  assert.match(stderr, /Still running: "blocks" \(1 finished\)/);
  assert.match(stderr, /\n      \d+ \S+ sleep 602\n/);
});

test("a hung test is named with its group when an earlier test with the same name has finished", (t) => {
  const { status, stderr } = hangingRun(t, "same", 'import { writeFileSync } from "node:fs"; import { describe, test } from "node:test"; describe("iPhone", () => { test("opens", () => {}); }); describe("Android", () => { test("opens", () => { writeFileSync("ready", ""); return new Promise(() => setInterval(() => {}, 1000)); }); });');
  assert.equal(status, 1);
  assert.match(stderr, /Still running: "Android > opens" \(1 finished\)/);
});

test("a file whose test ends but leaves a process holding its output fails, and that process is stopped", (t) => {
  const { cwd, status, stderr } = hangingRun(t, "leaves", 'import { spawnSync } from "node:child_process"; import { test } from "node:test"; test("leaves", () => { spawnSync("sh", ["-c", "sleep 603 & echo $! >pid; (while kill -0 $PPID; do sleep 0.02; done 2>/dev/null; : > ready) &"], { stdio: "inherit" }); });');
  const left = Number(readFileSync(join(cwd, "pid"), "utf8"));
  t.after(() => isAlive(left) && process.kill(left, "SIGKILL"));
  assert.equal(status, 1, stderr);
  assert.match(stderr, /leaves\.test\.mjs didn't finish within 0\.1 s, so it was stopped/);
  assert.equal(isAlive(left), false, "a process whose launcher has exited is stopped too");
});

test("a root test failure with an open issue names that issue", () => {
  const [notice, ...rest] = knownIssueNotices("Error: ci-status watchers still run in /tmp/x:\n1 python3");
  assert.match(notice, /^::notice::KNOWN ISSUE #15849: .*\/issues\/15849$/);
  assert.deepEqual(rest, []);
  assert.deepEqual(knownIssueNotices("Error: something new"), []);
});

test("a change to the Linux ELF checks official-plugins.py imports runs the official plugins tests", () => {
  for (const file of ["scripts/linux/runtime_files.py", "scripts/linux/elf_fixture.py"]) {
    assert.ok(selectGlobs({ eventName: "pull_request", allGlobs: [], changedFiles: [file] }).globs.includes("scripts/release/official-plugins.test.mjs"), file);
  }
  assert.ok(!selectGlobs({ eventName: "pull_request", allGlobs: [], changedFiles: ["scripts/linux/x11_click.py"] }).globs.includes("scripts/release/official-plugins.test.mjs"));
});

test("ordinary crate edits run the fast embed test without the full workflow-paths suite, while manifest, workflow and cargo-path changes still run workflow-paths", () => {
  const tests = rootTests();
  const sources = new Map(tests.map((testFile) => [testFile, readFileSync(testFile, "utf8")]));
  const route = routing(tests, sources);
  for (const file of ["crates/ardia-ui/src/sidebar/row.rs", "crates/ardia-state/src/tabs.rs", "crates/ardia-omnibox/src/lib.rs"]) {
    const picked = route(file);
    assert.ok(picked.includes("scripts/ci/workflow-embeds.test.mjs"), `${file} runs workflow-embeds.test.mjs`);
    assert.ok(!picked.includes("scripts/ci/workflow-paths.test.mjs"), `${file} skips workflow-paths.test.mjs`);
  }
  for (const file of ["Cargo.toml", "crates/ardia-ui/Cargo.toml", ".github/workflows/gpui.yml", "scripts/lib/cargo-path.sh", "scripts/linux/build-gpui.sh", "scripts/agent/locked"]) {
    assert.ok(route(file).includes("scripts/ci/workflow-paths.test.mjs"), `${file} runs workflow-paths.test.mjs`);
  }
});

test("every root test Checks skips is run unconditionally by Conventions", () => {
  const conventions = readFileSync(".github/workflows/conventions.yml", "utf8");
  assert.doesNotMatch(conventions, /^\s*paths:/m);
  for (const file of CONVENTIONS_OWNED_TESTS) {
    assert.ok(conventions.includes(file), `${file} is run by conventions.yml`);
  }
});

const macSources = () => new Map(rootTests().map((file) => [file, readFileSync(file, "utf8")]).filter(([file, source]) => needsMac(file, source)));

test("a pull request runs the Mac-only tests it changes or whose scripts it changes, and starts no Mac otherwise", () => {
  const sources = macSources();
  const picked = (...changedFiles) => macTestFiles({ changedFiles, sources });
  for (const file of ["scripts/lib/pid.test.mjs", "scripts/lib/app-pid.sh", "scripts/agent/config_matrix/live.py"]) {
    assert.deepEqual(picked(file), ["scripts/lib/pid.test.mjs"], file);
  }
  assert.ok(picked(".agents/skills/release/scripts/feed.sh").includes("scripts/release/feed-sh.test.mjs"));
  assert.ok(picked("scripts/dev-hot").includes("scripts/dev-hot.test.mjs"));
  assert.ok(picked("packages/core-rs/scripts/build-xcframework.sh").includes("scripts/lib/cargo-path.test.mjs"), "a file named outside the script folders counts too");
  assert.ok(picked("packages/ardiacore/prebuilt-engines.tsv").includes("packages/ardiacore/tests/engine-match.test.mjs"));
  assert.ok(picked("engine/ardiacore/src/ardia/core/ac_video_upscaling.mm").includes("packages/ardiacore/tests/video-upscaling.test.mjs"));
  for (const file of ["scripts/release/README.md", "crates/ardia-ui/src/lib.rs", "scripts/ci/promises.test.mjs", "scripts/lib/new.test.mjs"]) assert.deepEqual(picked(file), [], file);
  const all = picked(".github/workflows/macos-scripts.yml");
  assert.ok(all.length > 25);
  assert.deepEqual(macTestFiles({ changedFiles: null, sources }), all, "an unreadable diff runs them all");
  for (const file of ["quick-gate", "stable-gate"]) assert.ok(all.includes(`scripts/benchmarks/desktop/${file}.test.mjs`), `perf-gate.yml runs ${file} only by hand`);
});

test("a Mac-only skip in a file the Mac job can't find fails the Linux run", () => {
  const found = `test("t", { skip: process.platform !== ${JSON.stringify("darwin")} && "needs codesign" }, () => {});`;
  assert.equal(macSkipLeftOut("a.test.mjs", found, "needs codesign", "linux"), false);
  assert.equal(macSkipLeftOut("a.test.mjs", 'import { onMac } from "./mac.mjs";', "needs codesign", "linux"), true);
  assert.equal(macSkipLeftOut("scripts/ci/promises.test.mjs", found, "needs codesign", "linux"), true);
  assert.equal(macSkipLeftOut("a.test.mjs", "", "needs a build Mac, where ARDIA_TEST_REAL_CARGO=1 starts cargo", "linux"), false);
  assert.equal(macSkipLeftOut("a.test.mjs", "", "needs codesign", "darwin"), false);
});

test("the Mac job starts on every file that selects a test, and plans from the sources Checks plans from", () => {
  const read = (name) => YAML.parse(readFileSync(`.github/workflows/${name}`, "utf8"));
  const { on, jobs } = read("macos-scripts.yml");
  const triggers = on.pull_request.paths.map(globToRegExp);
  const sources = macSources();
  const missed = trackedFiles().filter((file) => !triggers.some((trigger) => trigger.test(file)) && macTestFiles({ changedFiles: [file], sources }).length);
  assert.deepEqual(missed, []);
  for (const glob of allGlobs) {
    const added = glob.replace("**/", "new/").replace("*", "new");
    assert.ok(triggers.some((trigger) => trigger.test(added)), `a Mac-only test added at ${added} starts the workflow`);
  }
  assert.equal(jobs.plan.steps[0].with["sparse-checkout"], read("checks.yml").jobs.changes.steps[0].with["sparse-checkout"]);
  assert.equal(jobs.plan["runs-on"], "ubuntu-24.04");
  assert.equal(jobs.test.if, "${{ !cancelled() && needs.plan.outputs.mac == 'true' }}");
  for (const id of ["plan", "test"]) assert.equal(jobs[id].steps.find((step) => step.uses?.startsWith("actions/checkout@")).with["fetch-depth"], 2, `${id} compares the merge with its base`);
});
