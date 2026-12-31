import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, globSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { test } from "node:test";
import { pathToFileURL } from "node:url";
import { chooseShards, fileWeight, fillsARunner, globToRegExp, knownIssueNotices, macSkipLeftOut, macTestFiles, macTestUnits, macWeight, namedPaths, namesFile, needsMac, partitionFiles, readRootTestGlobs, scopedTestFiles, selectGlobs, shardOnePenalty, skipExpected, testUnits, testSource } from "./select-root-tests.mjs";
import { requirePackage } from "../lib/packages.cjs";
import { isAlive } from "../lib/pid.mjs";
import { STUCK } from "../lib/stuck.mjs";
import "../lib/scratch-git.mjs";

const YAML = requirePackage("yaml");

const allGlobs = readRootTestGlobs();
const fullShards = [1, 2, 3, 4];

test("test:root reports a worker's exit code or signal even before it reports a test", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "worker-exit-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const script = JSON.parse(readFileSync("package.json", "utf8")).scripts["test:root"];
  const flags = script.split(/\s+/).filter((arg) => arg.startsWith("--test"));
  const { NODE_TEST_CONTEXT, ...env } = process.env;
  const files = [join(dir, "quit.mjs"), join(dir, "killed.mjs")];
  writeFileSync(files[0], "process.exitCode = 17;");
  writeFileSync(files[1], 'process.kill(process.pid, "SIGKILL");');
  const { status, stdout, stderr } = spawnSync(process.execPath, [...flags, ...files], { env, encoding: "utf8", timeout: STUCK });
  assert.equal(status, 1, stderr);
  assert.match(stdout + stderr, /quit\.mjs.*exit 17/);
  if (process.platform !== "win32") assert.match(stdout + stderr, /killed\.mjs.*SIGKILL/);
});

test("full runs and unavailable file lists plan every shard", () => {
  for (const input of [
    { eventName: "push" },
    { eventName: "pull_request", fullCi: "true", changedFiles: ["apps/site/index.ts"] },
    { eventName: "pull_request", changedFiles: [".github/workflows/ci.yml"] },
    { eventName: "pull_request", changedFiles: null },
  ]) {
    const { full } = selectGlobs({ ...input, allGlobs });
    assert.equal(full, true);
    assert.deepEqual(chooseShards({ full, files: [] }), fullShards);
  }
  assert.deepEqual(chooseShards({ full: false, files: null }), fullShards);
});

test("a PR changing any file the pipefail lint scans runs that lint, wherever the file sits", () => {
  for (const file of ["engine/scripts/ci/commit-tables.sh", "engine/patches/build/env.sh", "scripts/dev/agent/guard-git", "crates/app/resources/ubo.sh", "engine/windows/toolchain.bash"]) {
    const { full, globs } = selectGlobs({ eventName: "pull_request", allGlobs, changedFiles: [file] });
    assert.equal(full, false, file);
    assert.ok(globs.includes("tools/checks/lint-pipefail-readers.test.mjs"), file);
  }
  for (const file of ["engine/scripts/ci/superseded_tables.py", "crates/app/src/lib.rs", "third_party/gpui/script.sh"]) {
    const { globs } = selectGlobs({ eventName: "pull_request", allGlobs, changedFiles: [file] });
    assert.ok(!globs.includes("tools/checks/lint-pipefail-readers.test.mjs"), file);
  }
});

test("a scoped PR gets as many shards as its estimated seconds need, whatever its file count", () => {
  const plan = (files, penalty = 0) => chooseShards({ full: false, files, penalty }).length;
  const small = Array.from({ length: 40 }, (_, i) => `test-${i}.test.mjs`);
  assert.equal(plan([]), 1);
  assert.equal(plan(small), 1);
  const slow = ["scripts/perf/desktop/rival-stop.test.mjs", "scripts/dev/agent/run.test.mjs"];
  assert.equal(plan(slow), 2);
  assert.equal(plan([slow[0]]), 1);
  assert.equal(plan([slow[0]], shardOnePenalty({ RUN_DOCS: "true", RUN_PIN: "true" })), 2);
  const agentAndRelease = globSync(["scripts/dev/agent/*.test.mjs", "scripts/release/*.test.mjs", "scripts/ci/*.test.mjs"]);
  assert.ok(plan(agentAndRelease) >= 3, String(plan(agentAndRelease)));
  assert.deepEqual(chooseShards({ full: false, files: globSync(allGlobs) }), fullShards);
});

test("every root test lands exactly once with balanced work including shard one's extra steps", () => {
  const files = globSync(allGlobs).sort();
  assert.ok(files.length > 100);
  assert.ok(files.includes("scripts/dev/agent/run.test.mjs"));
  assert.deepEqual(files.filter((file) => file.startsWith("scripts/agent/")), []);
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
    assert.deepEqual(partitionFiles(units.toReversed(), fullShards.length, penalty), partitionFiles(units, fullShards.length, penalty));
  }
  assert.ok(Math.max(...units.map(fileWeight)) <= 30, "a file longer than a shard's whole budget needs an entry in TEST_PARTS, or no shard count helps");
});

test("a split file keeps its weight and becomes every part of itself once", () => {
  const files = globSync(allGlobs).sort();
  const units = testUnits(files);
  assert.deepEqual([...new Set(units.map((unit) => unit.split("#")[0]))], files);
  const split = files.filter((file) => testUnits([file]).length > 1);
  assert.ok(split.includes("scripts/dev/agent/run.test.mjs"));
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

const rootTests = () => globSync(allGlobs).map((file) => file.replace(/\\/g, "/")).sort();
const trackedFiles = () => execFileSync("git", ["ls-files", "-z"], { encoding: "utf8", maxBuffer: 1 << 30 }).split("\0").filter(Boolean);
const CONTRACT_TEST = "scripts/ci/select-root-tests.test.mjs";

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
  const { on, jobs } = YAML.parse(readFileSync(".github/workflows/ci.yml", "utf8"));
  assert.equal(on.pull_request.paths, undefined);
  assert.equal(jobs["root-tests"].needs, "gate");
  return [];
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
  assert.ok(tests.length > 150 && tests.includes("tools/checks/invariants.test.mjs") && tests.includes("tools/checks/security/boundaries.test.mjs"));
  const route = routing(tests, sources);
  const routes = new Map();
  const gaps = [];
  for (const testFile of tests) {
    const named = namedRepoFiles(testFile, sources.get(testFile), tracked);
    for (const file of named) {
      if (!routes.has(file)) routes.set(file, route(file));
      if (!routes.get(file).includes(testFile)) gaps.push(`${file} leaves ${testFile} out of the scoped run`);
    }
    if (testFile === CONTRACT_TEST) continue;
    gaps.push(...checksGaps(named).map((gap) => `${gap} though ${testFile} reads it`));
  }
  for (const [testFile, path] of [
    ["tools/checks/invariants.test.mjs", ".github/land/gate.cjs"],
    ["tools/checks/invariants.test.mjs", "tools/lint-rules/design-system.cjs"],
    ["tools/checks/invariants.test.mjs", "tools/checks/invariants-baseline.json"],
    ["engine/scripts/op-coverage.test.mjs", "spec/engine/desktop-tab-ops.json"],
    ["scripts/release/preflight.test.mjs", "spec/data/official-plugins.json"],
    ["engine/windows/tests/launch_features.test.mjs", "crates/engine/src/page_script.js"],
  ]) {
    assert.ok(namedRepoFiles(testFile, sources.get(testFile), tracked).includes(path), `${testFile} still names ${path}`);
  }
  assert.deepEqual(gaps, []);
});

test("a pull request that changes a root test or one of its checks runs this contract", () => {
  const checks = globSync("tools/checks/invariants/*.mjs").map((file) => file.replace(/\\/g, "/"));
  assert.ok(checks.includes("tools/checks/invariants/plugin-watch-short-reads.mjs"));
  const picks = (file) => {
    const { full, globs } = selectGlobs({ eventName: "pull_request", allGlobs, changedFiles: [file] });
    return full || globs.includes(CONTRACT_TEST);
  };
  assert.deepEqual([...rootTests(), ...checks, "tools/checks/invariants/new.mjs"].filter((file) => !picks(file)), []);
  assert.ok(!picks("scripts/check.sh") && !picks("crates/ui/src/lib.rs"));
});

function scannedFiles(source, tracked) {
  const corpus = source.match(/const corpusPaths = tracked\(([^)]*)\)\s*\.filter\(\(path\) => \/(.+?)\/\.test\(path\)/);
  const appKit = source.match(/"ls-files", "-z", "--", ((?:"\*\.\w+",?\s*)+)\]/);
  assert.ok(corpus && appKit, "tools/checks/invariants.test.mjs no longer scans the pub item corpus or AppKit sources the way this contract reads them");
  const roots = [...corpus[1].matchAll(/"([^"]+)"/g)].map(([, root]) => root);
  const corpusExtension = new RegExp(corpus[2]);
  const appKitExtensions = [...appKit[1].matchAll(/"\*(\.\w+)"/g)].map(([, extension]) => extension);
  return tracked.filter((file) => (roots.some((root) => file.startsWith(`${root}/`)) && corpusExtension.test(file))
    || appKitExtensions.some((extension) => file.endsWith(extension)));
}

test("a pull request that changes a file invariants scans without naming runs it", () => {
  const testFile = "tools/checks/invariants.test.mjs";
  const tracked = trackedFiles();
  const scanned = scannedFiles(readFileSync(testFile, "utf8"), tracked);
  for (const prefix of [["apps", "ios"], ["apps", "android"], ["apps", "dashboard"], ["spec", "data"], ["scripts/dev", "agent"], ["plugins", "cli"]].map(([top, folder]) => `${top}/${folder}/`)) {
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
  assert.ok(scripts.includes("scripts/build/windows/keep-in-front.ps1") && scripts.some((file) => file.startsWith("scripts/dev/test-lab/")));
  assert.deepEqual([...scripts, "scripts/dev/agent/new.ps1", "tools/new.psm1"].filter((file) => !picksFor(file)("tools/checks/invariants.test.mjs")), []);
});

test("every shell script picks the invariants, which look for a second copy of it", () => {
  const scripts = execFileSync("git", ["ls-files", "-z", "--", "*.sh", ":!third_party"], { encoding: "utf8" }).split("\0").filter(Boolean);
  assert.ok(scripts.includes("packaging/cli/install.sh") && scripts.includes("infra/site/deploy.sh"));
  assert.deepEqual([...scripts, "new.sh"].filter((file) => !picksFor(file)("tools/checks/invariants.test.mjs")), []);
});

test("a pull request that changes anything the privacy host scan reads runs it", () => {
  const scan = readFileSync("tools/checks/privacy-endpoints.test.mjs", "utf8").match(/const SCANNED = \[([\s\S]*?)\];/)[1];
  const roots = [...scan.matchAll(/"([^"]+)"/g)].map((match) => match[1]);
  assert.deepEqual(roots, ["spec/data/official-plugins.json", "crates", "engine", "spec/data"]);
  for (const file of ["spec/privacy.md", ...roots.map((root) => (root.endsWith(".json") ? root : `${root}/src/new.rs`))]) {
    const { full, globs } = selectGlobs({ eventName: "pull_request", fullCi: "", allGlobs: readRootTestGlobs(), changedFiles: [file] });
    assert.ok(full || globs.includes("tools/checks/privacy-endpoints.test.mjs"), file);
  }
});

test("a pull request that changes any script the entry guard scan reads runs it", () => {
  const testFile = "scripts/lib/entry-guards.test.mjs";
  const scan = readFileSync(testFile, "utf8").match(/"ls-files", "-z", ([^\]]*)\]/)[1];
  const extensions = [...scan.matchAll(/"\*(\.\w+)"/g)].map(([, extension]) => extension);
  assert.ok(extensions.length >= 5);
  for (const folder of ["scripts/release", "scripts/dev/agent", "scripts/perf", "apps/dashboard/src", "apps/docs/scripts", "extras"]) {
    for (const extension of extensions) {
      const file = `${folder}/new${extension}`;
      const { full, globs } = selectGlobs({ eventName: "pull_request", allGlobs, changedFiles: [file] });
      assert.ok(full || globs.includes(testFile), file);
    }
  }
});

test("a pull request that changes any Python script runs the thread pool scan", () => {
  for (const file of ["scripts/build/linux/new.py", "scripts/release/new.py", "apps/dashboard/pipeline/new.py", "scripts/dev/agent/film-gnome", "engine/scripts/ci/bin/timeout"]) {
    const { full, globs } = selectGlobs({ eventName: "pull_request", allGlobs: [], changedFiles: [file] });
    assert.ok(full || globs.includes("scripts/python-pools.test.mjs"), file);
  }
  assert.ok(!selectGlobs({ eventName: "pull_request", allGlobs: [], changedFiles: ["scripts/build/linux/smoke.mjs"] }).globs.includes("scripts/python-pools.test.mjs"));
});

test("a pull request that changes any script the hello scan reads runs it", () => {
  const testFile = "scripts/lib/control-start.test.mjs";
  const scan = new RegExp(readFileSync(testFile, "utf8").match(/filter\(\(path\) => \/(.*?)\/\.test\(path\)/)[1]);
  const scanned = trackedFiles().filter((file) => file.startsWith("scripts/") && scan.test(file));
  assert.ok(scanned.length > 100 && scanned.some((file) => file.endsWith(".ps1")) && scanned.some((file) => file.startsWith("scripts/dev/agent/")));
  for (const file of scanned) {
    const { full, globs } = selectGlobs({ eventName: "pull_request", allGlobs, changedFiles: [file] });
    assert.ok(full || globs.includes(testFile), file);
  }
});

test("a pull request that changes any script the process group scan reads runs it", () => {
  const testFile = "scripts/lib/end-group.test.mjs";
  const scan = new RegExp(readFileSync(testFile, "utf8").match(/filter\(\(file\) => \/(.*?)\/\.test\(file\)\)\.filter/)[1]);
  const scanned = trackedFiles().filter((file) => file.startsWith("scripts/") && scan.test(file));
  for (const file of ["scripts/dev/agent/repeat-check.test.mjs", "scripts/dev/agent/run", "scripts/build/linux/package.py"]) assert.ok(scanned.includes(file), file);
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
    ["scripts/lib/ci-status-watchers.test.mjs", () => everything, ["scripts/dev/agent/ci-status-fixtures.mjs", "scripts/build/linux/reauth-check.test.mjs"]],
    ["scripts/lib/scratch-git.test.mjs", () => everything, ["tools/checks/conventions/conventions.test.mjs", "engine/windows/prebuilt_test.py", "engine/patches/build/tests/test_platform_tooling.py"]],
    ["scripts/lib/packages.test.mjs", matching(/tracked\.filter\(\(name\) => \/(.+?)\/\.test\(name\)/), ["engine/engine-key.test.mjs", ".github/land/gate.cjs", "scripts/build/linux/smoke.mjs"]],
    ["scripts/build/linux/reauth-check.test.mjs", () => everything, ["scripts/password-edit-check.mjs", "scripts/dev/agent/warm-main-lib.mjs"]],
    ["scripts/release-notes-paths.test.mjs", matching(/filter\(\(file\) => \/(.+?)\/\.test\(file\)/), ["scripts/build/linux/package.py", ".github/workflows/verify-formal.yml", "scripts/release/channel-test.sh"]],
    ["engine/scripts/fetch-ci-engine.test.mjs", (source) => {
      assert.ok(source.includes(python), "the Python scan reads other files now, so match runsPython to it");
      return (file) => file.endsWith(".py") || (/(^|\/)[^./]+$/.test(file) && statSync(file, { throwIfNoEntry: false })?.isFile() && /^#!.*python/.test(readFileSync(file, "utf8")));
    }, ["scripts/build/linux/package.py", "engine/scripts/ci/bin/timeout", "crates/web-demo/"]],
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
    ["apps/site/server/test/storage.test.mjs", "infra/site/hexclave.deploy.ts"],
    ["scripts/lib/git-fetch.test.mjs", "scripts/dev/agent/film-gnome"],
    ["scripts/dev/symbols/build-versions.test.mjs", "scripts/build/linux/new.mjs"],
    ["scripts/dev/symbols/build-versions.test.mjs", "apps/dashboard/src/new.tsx"],
    ["scripts/ci/app-types.test.mjs", "apps/site/src/pages/new.astro"],
    ["scripts/ci/app-types.test.mjs", "apps/dashboard/new.ts"],
    ["scripts/dev/agent/run.test.mjs", "scripts/build/linux/new.sh", phrase("gh", "auth", "status")],
    ["scripts/dev/agent/run.test.mjs", "engine/new.sh", phrase("gh", "auth", "status")],
    ["scripts/ci/metal-toolchain.test.mjs", "scripts/release/new.sh", phrase("xcodebuild", "-downloadComponent", "MetalToolchain")],
    ["scripts/lib/cargo-path.test.mjs", "apps/ios/scripts/new", 'PATH="$HOME/.cargo/bin:$PATH"'],
    ["scripts/lib/cargo-path.test.mjs", "scripts/build/windows/new.ps1", '$env:USERPROFILE\\.cargo\\bin'],
    ["scripts/lib/cargo-path.test.mjs", "scripts/mobile/new.sh", 'rustup target add "$target"'],
    ["scripts/release/sparkle-key.test.mjs", "crates/app/build.rs", ["sign", "update"].join("_")],
  ]) {
    assert.ok(picksFor(file, () => text ?? "")(testFile), `${file} runs ${testFile}`);
    if (text) assert.ok(!picksFor(file, () => "")(testFile), `${file} without that text leaves out ${testFile}`);
  }
  const scans = ["lib/ci-status-watchers", "lib/scratch-git", "lib/packages", "build/linux/reauth-check", "release-notes-paths", "engine/fetch-ci-engine", "lib/git-fetch", "dev/symbols/build-versions", "ci/app-types", "dev/agent/run", "ci/metal-toolchain", "lib/cargo-path", "release/sparkle-key"].map((name) => `scripts/${name}.test.mjs`);
  for (const file of ["crates/ui/src/lib.rs", "crates/app/Cargo.toml", "third_party/gpui/gpui/src/window.rs", "apps/ios/App/New.swift", "apps/android/app/src/main/New.kt"]) {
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
  const python = "engine/scripts/fetch-ci-engine.test.mjs";
  assert.ok(!picksFor("scripts/dev/agent/new", () => "#!/usr/bin/env node\n")(python) && !picksFor("scripts/build/linux/new.mjs", () => "")(python) && !picksFor("third_party/gpui/new.py")(python));
  assert.ok(picksFor("scripts/dev/agent/new", () => "#!/usr/bin/env python3\n")(python) && picksFor("scripts/dev/agent/new", () => null)(python));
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
  write("package.json", JSON.stringify({ scripts: { "test:root": 'node --test "scripts/**/*.test.mjs" "engine/scripts/**/*.test.mjs"' } }));
  const [python, cargo, signedIn, sparkle] = ["engine/scripts/fetch-ci-engine", "scripts/lib/cargo-path", "scripts/dev/agent/run", "scripts/release/sparkle-key"].map((name) => `${name}.test.mjs`);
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
    "scripts/build/windows/new.ps1": '$env:USERPROFILE\\.cargo\\bin\n',
    "infra/docs/new": "#!/usr/bin/env python3\n",
    "engine/new.sh": `${["gh", "auth", "status"].join(" ")}\n`,
    "apps/docs/new.md": "text no scan reads\n",
  });
  assert.deepEqual(picked.ran, [signedIn, python, cargo].sort());
  assert.deepEqual([picked.plan, picked.planInFull], [planned(3, [1]), planned(3, [1])]);
  assert.ok(picked.fetched("scripts/build/windows/new.ps1") && !picked.fetched("apps/docs/new.md"), "only a file some scan may read is fetched");
  const plain = plans({ "scripts/build/windows/new.ps1": "Get-Date\n", "infra/docs/new": "#!/bin/sh\n" });
  assert.deepEqual([plain.plan, plain.planInFull, plain.ran], [planned(0, [1]), planned(0, [1]), []]);
  const deleted = plans({ "infra/docs/gone": null, "infra/docs/new": "#!/bin/sh\n" });
  assert.deepEqual([deleted.plan, deleted.planInFull, deleted.ran], [planned(1, [1]), planned(1, [1]), [python]]);
  const linked = plans({ "infra/docs/new": { target: "gone" } });
  assert.deepEqual([linked.plan, linked.planInFull, linked.ran], [planned(3, [1]), planned(1, [1]), [python]], "a link counts as unreadable, never as the path it holds");
  const offline = plans({ "scripts/build/windows/new.ps1": "Get-Date\n" }, { offline: true });
  assert.deepEqual([offline.plan, offline.planInFull], [planned(3, [1]), planned(0, [1])], "a file that can't be read counts as one its scans may fail on");
});

test("the named-path contract reads literal, relative and folder paths and flags each gap", () => {
  const testFile = "tools/checks/invariants.test.mjs";
  const tracked = ["tools/brand/ardia/source/app-icon.svg", "apps/site/src/assets/app-icon.svg", "tools/checks/a-baseline.json", "spec/x/one.md", "spec/x/two.md", "spec/y.md", "notes/b.txt", "README.md"];
  const source = 'read("tools/brand/ardia/source/app-icon.svg"); read(`apps/site/src/assets/app-icon.svg`); import x from "./a-baseline.json"; files(\'spec/x\'); read(`${dir}/y.md`); "spec/*.md"; "README.md"; "notes"';
  assert.deepEqual(namedRepoFiles(testFile, source, tracked), [
    "README.md", "apps/site/src/assets/app-icon.svg", "spec/x/one.md", "spec/x/two.md", "tools/brand/ardia/source/app-icon.svg", "tools/checks/a-baseline.json",
  ]);
  assert.deepEqual(namedPathGaps(testFile, ["tools/brand/ardia/source/app-icon.svg", "apps/site/src/assets/app-icon.svg"]), []);
  assert.deepEqual(namedPathGaps(testFile, ["apps/ios/Ardia/App.swift", "notes/b.txt", "README.md"], { fixtures: ["README.md"] }), [
  ]);
  const opCoverage = "engine/scripts/op-coverage.test.mjs";
  const sources = new Map([[opCoverage, 'readFileSync("spec/engine/desktop-tab-ops.json"); scan("engine/windows/src/ardia/win")']]);
  assert.deepEqual(namedPathGaps(opCoverage, ["spec/engine/desktop-tab-ops.json", "engine/windows/src/ardia/win/tab.cc"], { sources }), []);
  assert.deepEqual(namedPathGaps(opCoverage, ["spec/engine/desktop-tab-ops.json"], { sources: new Map([[opCoverage, ""]]) }), [
    `spec/engine/desktop-tab-ops.json leaves ${opCoverage} out of the scoped run`,
  ]);
  assert.equal(namesFile(new Set(["spec"]), "spec/engine/build.md"), false);
  assert.equal(namesFile(new Set(["spec/engine"]), "spec/engine/build.md"), true);
  assert.equal(namesFile(new Set(["spec/engine/build"]), "spec/engine/build.md"), false);
});

test("the invariants scan contract follows the test's own corpus roots and extensions", () => {
  const tracked = ["apps/ios/App.swift", "apps/ios/logo.png", "infra/tool.swift", "infra/x.ts", "crates/a/src/lib.rs", "spec/x.md"];
  const source = 'const corpusPaths = tracked("crates", "apps")\n    .filter((path) => /\\.(?:rs|swift)$/.test(path) && ok);\nexecFileSync("git", ["ls-files", "-z", "--", "*.rs", "*.swift"])';
  assert.deepEqual(scannedFiles(source, tracked), ["apps/ios/App.swift", "infra/tool.swift", "crates/a/src/lib.rs"]);
});

test("a check in its own file counts for the test that runs it", () => {
  const testFile = "tools/checks/invariants.test.mjs";
  const checks = globSync("tools/checks/invariants/*.mjs").map((file) => file.replace(/\\/g, "/"));
  assert.ok(checks.length > 0);
  const named = namedPaths(testFile, testSource(testFile));
  const macTest = "tools/checks/mac-invariants.test.mjs";
  const macSource = `${testSource(testFile)}\nprocess.platform === ${JSON.stringify("darwin")}`;
  for (const check of checks) {
    assert.ok(named.has(check), `a change to ${check} doesn't run it`);
    assert.deepEqual(macTestFiles({ changedFiles: [check], sources: new Map([[macTest, macSource]]) }), [macTest], `a change to ${check} doesn't run it on the Mac`);
  }
  assert.ok(named.has("scripts/lib/gpui-source.mjs") && !named.has("lib/gpui-source.mjs"), "a path in a check is relative to the check's own folder");
  assert.match(readFileSync("scripts/ci/select-root-tests.mjs", "utf8"), /macSkipLeftOut\(file, testSource\(file\), reason\)/);
  assert.equal(testSource("scripts/check.test.mjs"), readFileSync("scripts/check.test.mjs", "utf8"));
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
  write("package.json", JSON.stringify({ scripts: { "test:root": 'node --test "scripts/**/*.test.mjs" "engine/scripts/**/*.test.mjs" "engine/scripts/**/*.test.mjs"' } }));
  write("spec/engine/desktop-tab-ops.json", "{}");
  write("spec/engine/unread.json", "{}");
  const pass = 'import { test } from "node:test"; test("ok", () => {});';
  write("engine/scripts/op-coverage.test.mjs", `const spec = "spec/engine/desktop-tab-ops.json";\n${pass}`);
  write("scripts/dev/agent/other.test.mjs", `const spec = "spec/engine/other.json";\n${pass}`);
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
    ran: ["engine/scripts/op-coverage.test.mjs"],
  });
  assert.deepEqual(run("spec/engine/unread.json").ran, []);
});

const listUnits = `import { registerHooks } from "node:module";
registerHooks({ load: (url, context, next) => {
  const loaded = next(url, context);
  return url.endsWith("/select-root-tests.mjs") ? { ...loaded, source: String(loaded.source).replaceAll("await runPool(assigned, concurrency)", "assigned.map((name) => (console.log('UNIT ' + name), { name, code: 0, durationMs: 0, output: '' }))") } : loaded;
} });`;
const listed = (output) => [...output.matchAll(/^UNIT (.+)$/gm)].map(([, unit]) => unit);

test("a full --run leaves out no file test:root names", (t) => {
  const cwd = mkdtempSync(join(tmpdir(), "root-full-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  const files = rootTests();
  for (const file of files) {
    mkdirSync(dirname(join(cwd, file)), { recursive: true });
    writeFileSync(join(cwd, file), "");
  }
  writeFileSync(join(cwd, "package.json"), readFileSync("package.json"));
  const env = { PATH: process.env.PATH, EVENT_NAME: "pull_request", FULL_CI: "true", SHARDS: String(fullShards.length) };
  const args = ["--import", `data:text/javascript,${encodeURIComponent(listUnits)}`, resolve("scripts/ci/select-root-tests.mjs"), "--run"];
  const units = fullShards.flatMap((shard) => {
    const output = execFileSync(process.execPath, args, { cwd, env: { ...env, SHARD: String(shard) }, encoding: "utf8" });
    return listed(output);
  });
  assert.deepEqual(units.sort(), testUnits(files).sort());
});

test("the Mac shards together run every part of every Mac-only test exactly once", () => {
  const { matrix } = YAML.parse(readFileSync(".github/workflows/_os-macos.yml", "utf8")).jobs.scripts.strategy;
  const asMac = `Object.defineProperty(process, "platform", { value: "darwin" });\n${listUnits}`;
  const args = ["--import", `data:text/javascript,${encodeURIComponent(asMac)}`, resolve("scripts/ci/select-root-tests.mjs"), "--run-mac"];
  const run = (SHARD) => spawnSync(process.execPath, args, { env: { PATH: process.env.PATH, FULL_CI: "true", SHARD: String(SHARD), SHARDS: String(matrix.shard.length) }, encoding: "utf8" });
  const units = matrix.shard.flatMap((shard) => {
    const { status, stdout, stderr } = run(shard);
    assert.equal(status, 0, stderr);
    return listed(stdout);
  });
  const files = [...macSources().keys()];
  assert.ok(files.length > 25);
  assert.deepEqual(units.sort(), macTestUnits(files).sort());
  assert.deepEqual([...new Set(units.map((unit) => unit.split("#")[0]))].sort(), files.sort());
  const beyond = run(matrix.shard.length + 1);
  assert.equal(beyond.status, 1);
  assert.match(beyond.stderr, /there is no shard 3 of 2/);
});

test("the Mac shards carry even work, start their slowest parts first and split every long file", () => {
  const units = macTestUnits([...macSources().keys()]);
  const shards = partitionFiles(units, 2, 0, macWeight);
  const [least, most] = shards.map(({ files }) => files.reduce((sum, unit) => sum + macWeight(unit), 0)).sort((a, b) => a - b);
  assert.ok(most - least <= 5, `${least} and ${most}`);
  for (const { files } of shards) assert.deepEqual(files.map(macWeight), files.map(macWeight).toSorted((a, b) => b - a));
  assert.ok(Math.max(...units.map(macWeight)) <= 40, "a Mac test file over 40 s needs an entry in MAC_PARTS");
  assert.deepEqual(macTestUnits(["scripts/release/macos-smoke.test.mjs"]).length, 4);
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

test("a test file that hangs is stopped and named", async (t) => {
  const { cwd, status, stderr } = hangingRun(t, "hangs", 'import { writeFileSync } from "node:fs"; import { test } from "node:test"; writeFileSync("pid", String(process.pid)); test("ends", () => {}); test("hangs", () => { writeFileSync("ready", ""); return new Promise(() => setInterval(() => {}, 1000)); });');
  assert.equal(status, 1);
  assert.match(stderr, /FAIL hangs\.test\.mjs .*signal=SIGKILL/);
  assert.match(stderr, /hangs\.test\.mjs didn't finish within 0\.1 s, so it was stopped/);
  assert.match(stderr, /Still running: "hangs" \(1 finished\)/);
  assert.match(stderr, /\n  \d+ \S+ \S*node .*hangs\.test\.mjs\n    \d+ \S+ \S*node .*hangs\.test\.mjs\n/);
  assert.match(stderr, /Failed files: hangs\.test\.mjs/);
  const pid = Number(readFileSync(join(cwd, "pid"), "utf8"));
  await t.waitFor(() => assert.equal(isAlive(pid), false, "the hung test itself is stopped too"), { timeout: STUCK });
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

test("a file whose test ends but leaves a process holding its output fails, and that process is stopped", async (t) => {
  const { cwd, status, stderr } = hangingRun(t, "leaves", 'import { spawnSync } from "node:child_process"; import { test } from "node:test"; test("leaves", () => { spawnSync("sh", ["-c", "sleep 603 & echo $! >pid; (while kill -0 $PPID; do sleep 0.02; done 2>/dev/null; : > ready) &"], { stdio: "inherit" }); });');
  const left = Number(readFileSync(join(cwd, "pid"), "utf8"));
  t.after(() => isAlive(left) && process.kill(left, "SIGKILL"));
  assert.equal(status, 1, stderr);
  assert.match(stderr, /leaves\.test\.mjs didn't finish within 0\.1 s, so it was stopped/);
  await t.waitFor(() => assert.equal(isAlive(left), false, "a process whose launcher has exited is stopped too"), { timeout: STUCK });
});

test("a root test failure with an open issue names that issue", () => {
  const [notice, ...rest] = knownIssueNotices("Error: ci-status watchers still run in /tmp/x:\n1 python3");
  assert.match(notice, /^::notice::KNOWN ISSUE #15849: .*\/issues\/15849$/);
  assert.deepEqual(rest, []);
  assert.deepEqual(knownIssueNotices("Error: something new"), []);
});

test("Python pool and lock callers run the Ctrl-C regressions", () => {
  const testFile = "scripts/build/linux/interruptible.test.mjs";
  const route = routing([testFile], new Map());
  for (const file of ["scripts/release/swift-shims.py", "engine/scripts/ci/tripwire.py", "scripts/dev/agent/film-gnome", "apps/dashboard/pipeline/ch_sync.py"]) {
    assert.ok(route(file).includes(testFile), file);
  }
});

test("a change to the build helpers official-plugins.py imports runs the official plugins tests", () => {
  for (const file of ["scripts/build/linux/runtime_files.py", "scripts/build/linux/elf_fixture.py", "scripts/build/linux/interruptible.py"]) {
    assert.ok(selectGlobs({ eventName: "pull_request", allGlobs: [], changedFiles: [file] }).globs.includes("scripts/release/official-plugins.test.mjs"), file);
  }
  assert.ok(!selectGlobs({ eventName: "pull_request", allGlobs: [], changedFiles: ["scripts/build/linux/x11_click.py"] }).globs.includes("scripts/release/official-plugins.test.mjs"));
});

test("ordinary crate edits run the fast embed test without the full workflow-paths suite, while manifest, workflow and cargo-path changes still run workflow-paths", () => {
  const tests = rootTests();
  const sources = new Map(tests.map((testFile) => [testFile, readFileSync(testFile, "utf8")]));
  const route = routing(tests, sources);
  for (const file of ["crates/ui/src/sidebar/row.rs", "crates/state/src/tabs.rs", "crates/omnibox/src/lib.rs"]) {
    const picked = route(file);
    assert.ok(picked.includes("scripts/ci/workflow-embeds.test.mjs"), `${file} runs workflow-embeds.test.mjs`);
    assert.ok(!picked.includes("scripts/ci/workflow-paths.test.mjs"), `${file} skips workflow-paths.test.mjs`);
  }
  for (const file of ["Cargo.toml", "crates/ui/Cargo.toml", ".github/workflows/ci.yml", "scripts/lib/cargo-path.sh", "scripts/build/linux/build.sh", "scripts/dev/agent/locked"]) {
    assert.ok(route(file).includes("scripts/ci/workflow-paths.test.mjs"), `${file} runs workflow-paths.test.mjs`);
  }
});

const macSources = () => new Map(rootTests().map((file) => [file, testSource(file)]).filter(([file, source]) => needsMac(file, source)));

test("a pull request runs the Mac-only tests it changes or whose scripts it changes, and starts no Mac otherwise", () => {
  const sources = macSources();
  const picked = (...changedFiles) => macTestFiles({ changedFiles, sources });
  for (const file of ["scripts/lib/pid.test.mjs", "scripts/lib/app-pid.sh", "scripts/dev/agent/config_matrix/live.py"]) {
    assert.deepEqual(picked(file), ["scripts/lib/pid.test.mjs"], file);
  }
  assert.ok(picked("scripts/release/feed.sh").includes("scripts/release/feed-sh.test.mjs"));
  assert.ok(picked("scripts/build/dev-hot").includes("scripts/build/dev-hot.test.mjs"));
  assert.ok(picked("scripts/mobile/build-core.sh").includes("scripts/lib/cargo-path.test.mjs"), "a file named outside the script folders counts too");
  assert.ok(picked("engine/prebuilt/macos-arm64.tsv").includes("engine/tests/engine-match.test.mjs"));
  assert.ok(picked("engine/core/src/ardia/core/ac_video_upscaling.mm").includes("engine/tests/video-upscaling.test.mjs"));
  for (const file of ["scripts/release/README.md", "crates/ui/src/lib.rs", "crates/app/src/shell/mod.rs", "scripts/ci/promises.test.mjs", "scripts/lib/new.test.mjs"]) assert.deepEqual(picked(file), [], file);
  assert.ok(selectGlobs({ eventName: "pull_request", fullCi: "false", allGlobs: readRootTestGlobs(), changedFiles: ["crates/app/src/shell/mod.rs"] }).globs.includes("tools/checks/invariants.test.mjs"), "Linux checks still run invariants.test.mjs for Rust changes");
  const all = picked(".github/workflows/_os-macos.yml");
  assert.ok(all.length > 25);
  assert.deepEqual(macTestFiles({ changedFiles: null, sources }), all, "an unreadable diff runs them all");
  for (const file of ["quick-gate", "stable-gate"]) assert.ok(all.includes(`scripts/perf/desktop/${file}.test.mjs`), `perf-gate.yml runs ${file} only by hand`);
});

test("a Mac-only skip in a file the Mac job can't find fails the Linux run", () => {
  const found = `test("t", { skip: process.platform !== ${JSON.stringify("darwin")} && "needs codesign" }, () => {});`;
  assert.equal(macSkipLeftOut("a.test.mjs", found, "needs codesign", "linux"), false);
  assert.equal(macSkipLeftOut("a.test.mjs", 'import { onMac } from "./mac.mjs";', "needs codesign", "linux"), true);
  assert.equal(macSkipLeftOut("scripts/ci/promises.test.mjs", found, "needs codesign", "linux"), true);
  assert.equal(macSkipLeftOut("a.test.mjs", "", "needs a build Mac, where ARDIA_TEST_REAL_CARGO=1 starts cargo", "linux"), false);
  assert.equal(macSkipLeftOut("a.test.mjs", "", "needs codesign", "darwin"), false);
});
