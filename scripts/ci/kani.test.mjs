import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { requirePackage } from "../lib/packages.cjs";
import { cfgHolds, declaredHarnesses, linuxCfg, reachableHarnesses } from "./kani-harnesses.mjs";
import { PR_BLOCKING_SUITES, REGISTRY, REPO, affectedSuites, checkCoverage, ciJobs, judge, kaniCommand, parseResults, readRegistry, runSuites, slowProofs, suiteHarnesses, trackedFiles } from "./kani.mjs";

const YAML = requirePackage("yaml");

function tree(t, files) {
  const root = mkdtempSync(join(tmpdir(), "kani-scan-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), text);
  }
  return root;
}

const proof = (name) => `#[cfg(kani)]\n#[kani::proof]\n#[kani::unwind(3)]\nfn ${name}() {}\n`;
const names = (root, entry) => reachableHarnesses(root, entry).harnesses.map((found) => found.name).sort();

test("every Kani proof in the repository belongs to a suite that compiles it", () => {
  const { declared, problems } = checkCoverage();
  assert.deepEqual(problems, []);
  const attributes = trackedFiles()
    .filter((file) => file.endsWith(".rs") && existsSync(join(REPO, file)))
    .flatMap((file) => readFileSync(join(REPO, file), "utf8").match(/^\s*#\[kani::proof/gm) ?? []);
  assert.equal(declared, attributes.length, "the scan misses a proof attribute");
});

test("a proof in a module no suite includes is reported with its file and name", (t) => {
  const root = tree(t, {
    [REGISTRY]: JSON.stringify({ suites: [{ name: "kept", file: "crates/a/proofs/kept.rs" }] }),
    "crates/a/proofs/kept.rs": proof("runs"),
    "crates/a/src/orphan.rs": proof("never_runs"),
  });
  const { problems } = checkCoverage(root, ["crates/a/proofs/kept.rs", "crates/a/src/orphan.rs"]);
  assert.equal(problems.length, 1);
  assert.match(problems[0], /crates\/a\/src\/orphan\.rs: proof never_runs is in no suite/);
});

test("a proof isn't covered by one of the same name in another module of its file", (t) => {
  const root = tree(t, {
    [REGISTRY]: JSON.stringify({ suites: [{ name: "one", file: "a.rs" }] }),
    "a.rs": `mod active {\n${proof("invariant")}}\n#[cfg(test)]\nmod tests {\n${proof("invariant")}}\n`,
  });
  const { problems } = checkCoverage(root, ["a.rs"]);
  assert.equal(problems.length, 1);
  assert.match(problems[0], /a\.rs: proof invariant is in no suite/);
});

test("a suite whose last proof was deleted is reported", (t) => {
  const root = tree(t, {
    [REGISTRY]: JSON.stringify({ suites: [{ name: "empty", file: "a.rs" }] }),
    "a.rs": "fn plain() {}\n",
  });
  assert.match(checkCoverage(root, ["a.rs"]).problems.join(), /suite empty has no proofs left/);
});

test("the scan follows modules the way rustc does", (t) => {
  const root = tree(t, {
    "src/lib.rs": [
      "mod flat;",
      "mod folder;",
      '#[path = "elsewhere/moved.rs"]\nmod renamed;',
      '#[path = "deep"]\nmod inline {\n    mod child;\n    #[path = "named.rs"]\n    mod other;\n}',
      'mod included {\n    include!("part.rs");\n}',
      '#[cfg_attr(kani, path = "for_kani.rs")]\nmod switched;',
    ].join("\n"),
    "src/flat.rs": `mod below;\n${proof("in_flat")}`,
    "src/flat/below.rs": proof("in_below"),
    "src/folder/mod.rs": `mod beside;\n${proof("in_folder")}`,
    "src/folder/beside.rs": proof("in_beside"),
    "src/elsewhere/moved.rs": `mod next;\n${proof("in_moved")}`,
    "src/elsewhere/next.rs": proof("in_next"),
    "src/deep/child.rs": proof("in_child"),
    "src/deep/named.rs": proof("in_named"),
    "src/part.rs": proof("in_part"),
    "src/for_kani.rs": proof("in_switched"),
  });
  assert.deepEqual(names(root, "src/lib.rs"), [
    "flat::below::in_below",
    "flat::in_flat",
    "folder::beside::in_beside",
    "folder::in_folder",
    "included::in_part",
    "inline::child::in_child",
    "inline::other::in_named",
    "renamed::in_moved",
    "renamed::next::in_next",
    "switched::in_switched",
  ]);
});

test("a proof CI's Linux build would compile out isn't counted as run, but is still declared", (t) => {
  const root = tree(t, {
    "lib.rs": [
      `#[cfg(target_os = "macos")]\nmod mac {\n${proof("on_mac")}}`,
      `#[cfg(test)]\nmod tests {\n${proof("in_tests")}}`,
      `#[cfg(not(target_os = "macos"))]\nmod other {\n${proof("elsewhere")}}`,
      proof("plain"),
    ].join("\n"),
  });
  assert.deepEqual(names(root, "lib.rs"), ["other::elsewhere", "plain"]);
  assert.deepEqual(declaredHarnesses(root, ["lib.rs"]).map((found) => found.fn).sort(), ["elsewhere", "in_tests", "on_mac", "plain"]);
});

test("a false inner cfg turns off its own module, not the rest of the file", (t) => {
  const root = tree(t, {
    "lib.rs": `mod tests {\n#![cfg(test)]\n${proof("hidden")}}\n${proof("real")}mod file;\n`,
    "file.rs": `#![cfg(test)]\n${proof("whole_file")}`,
  });
  assert.deepEqual(names(root, "lib.rs"), ["real"]);
});

test("strings, comments, characters and raw strings never open a module", (t) => {
  const root = tree(t, {
    "lib.rs": [
      'const A: &str = "mod ghost; { #[kani::proof] fn fake() {}";',
      'const B: &str = r#"mod ghost; " { fn fake() {}"#;',
      "const C: char = '{';\nconst D: u8 = b'\\'';\nfn borrow<'a>(text: &'a str) -> &'a str { text }",
      "/* mod ghost; { */",
      proof("real"),
    ].join("\n"),
  });
  assert.deepEqual(names(root, "lib.rs"), ["real"]);
});

test("cfg expressions evaluate as they do on CI", () => {
  const cfg = linuxCfg(["ed25519"]);
  for (const [expression, holds] of [
    ["kani", true],
    ["test", false],
    ["any(test, kani)", true],
    ["all(kani, not(test))", true],
    ['all(unix, not(target_os = "macos"))', true],
    ['feature = "ed25519"', true],
    ['feature = "boringssl"', false],
  ]) {
    assert.equal(cfgHolds(expression, cfg), holds, expression);
  }
});

const terse = `Thread 0: Checking harness a::one...
Thread 1: Checking harness a::two...
Thread 1:   - Stub: x -> y
Thread 1:
VERIFICATION RESULT:
 ** 0 of 3 failed

VERIFICATION:- SUCCESSFUL
Verification Time: 0.5s

Thread 0:
CBMC failed
VERIFICATION:- FAILED
`;

test("parallel output is read per thread", () => {
  assert.deepEqual(parseResults(terse), [
    { name: "a::one", ok: false, seconds: null },
    { name: "a::two", ok: true, seconds: 0.5 },
  ]);
});

test("a run fails for a failed, a missing and an unexpected proof", () => {
  const problems = judge(["a::one", "a::two", "a::three"], [...parseResults(terse), { name: "a::four", ok: true, seconds: 1 }]);
  assert.deepEqual(problems.map((problem) => problem.split(" ").slice(0, 3).join(" ")), ["a::one failed", "a::three is declared", "a::four ran but"]);
  assert.deepEqual(judge(["a::two"], [{ name: "a::two", ok: true, seconds: 1 }]), []);
});

test("a proof slow enough to hold up its suite alone is named", () => {
  const took = (name, seconds) => ({ name, ok: true, seconds });
  assert.deepEqual(slowProofs([took("a::quick", 98.2), took("a::limit", 180), took("a::unfinished", null)]), []);
  const [slow, ...others] = slowProofs([took("a::quick", 98.2), took("a::slow", 301.8)]);
  assert.match(slow, /^a::slow took 302 s, over 180 s/);
  assert.deepEqual(others, []);
});

test("a change runs the suites that compile it and no others", () => {
  const affected = (...paths) => affectedSuites(paths).map((suite) => suite.name);
  assert.deepEqual(affected(["docs", "nothing-reads-this.txt"].join("/")), []);
  assert.deepEqual(affected("crates/ardia-ui/src/content/toolbar.rs"), []);
  assert.deepEqual(affected("crates/ardia-app/src/reconcile/placement.rs"), ["app"]);
  assert.ok(affected("packages/core-rs/crates/ardia-sync-core/src/keys.rs").includes("state"), "ardia-state builds against ardia-sync-core");
  assert.ok(affected("third_party/gpui/gpui_apple/src/metal_renderer/transaction_wait.rs").includes("desktop-transitions"));
  assert.deepEqual(affected("crates/ardia-webkit/assets/webkit/logins.js"), ["webkit"], "include_str! makes an asset a build input");
  assert.deepEqual(affected("crates/ardia-state/tests/store_scale.rs"), []);
  assert.ok(affected("crates/ardia-units/README.md").includes("foundations"), "ardia-units compiles its README");
  const core = affected("packages/core-rs/Cargo.toml");
  assert.ok(core.includes("crypto") && core.includes("state") && !core.includes("app"), core.join());
  assert.ok(affected("Cargo.toml").includes("state"), "crates inherit their dependencies from the workspace manifest");
  assert.equal(affected(REGISTRY).length, readRegistry().suites.length);
});

test("a divided package runs every proof once, and a new one joins the part that names none", (t) => {
  const suites = [
    { name: "slow", packages: ["ardia-a"], proofs: ["proofs::slow"] },
    { name: "rest", packages: ["ardia-a"] },
  ];
  const root = tree(t, {
    [REGISTRY]: JSON.stringify({ suites }),
    "crates/a/Cargo.toml": '[package]\nname = "ardia-a"\n',
    "crates/a/src/lib.rs": "mod proofs;\n",
    "crates/a/src/proofs.rs": proof("slow") + proof("quick") + proof("brand_new"),
    "packages/core-rs/crates/.keep": "",
  });
  const part = (suite) => suiteHarnesses(suite, root).harnesses.map((found) => found.name).sort();
  assert.deepEqual(part(suites[0]), ["proofs::slow"]);
  assert.deepEqual(part(suites[1]), ["proofs::brand_new", "proofs::quick"]);
  assert.deepEqual(checkCoverage(root, ["crates/a/src/proofs.rs"]).problems, []);
  assert.throws(() => suiteHarnesses({ ...suites[0], proofs: ["proofs::renamed"] }, root), /names proofs that don't exist: proofs::renamed/);
});

test("a divided proof crate runs every proof once, and another crate's parts don't affect it", (t) => {
  const crate = (name) => ({ manifest: `crates/${name}/proofs/Cargo.toml`, root: `crates/${name}/proofs/lib.rs` });
  const suites = [
    { name: "a-slow", ...crate("a"), proofs: ["slow"] },
    { name: "a", ...crate("a") },
    { name: "b", ...crate("b") },
    { name: "c", file: "c.rs" },
  ];
  const files = ["crates/a/proofs/lib.rs", "crates/b/proofs/lib.rs", "c.rs"];
  const root = tree(t, {
    [REGISTRY]: JSON.stringify({ suites }),
    ...Object.fromEntries(files.map((file) => [file, proof("slow") + proof("quick")])),
  });
  const parts = suites.map((suite) => suiteHarnesses(suite, root));
  assert.deepEqual(parts.map(({ harnesses }) => harnesses.map((found) => found.name)), [["slow"], ["quick"], ["slow", "quick"], ["slow", "quick"]]);
  assert.deepEqual(parts.map(({ divided }) => divided), [true, true, false, false]);
  assert.deepEqual(checkCoverage(root, files).problems, []);
  assert.throws(() => suiteHarnesses({ ...suites[0], proofs: ["renamed"] }, root), /names proofs that don't exist: renamed/);
});

test("each divided crate in the registry runs every proof in exactly one part", () => {
  const { suites } = readRegistry();
  const divided = [
    ["crates/ardia-ui/proofs/lib.rs", ["desktop-transitions-glass", "desktop-transitions"]],
    ["crates/ardia-state/src/lib.rs", ["state-windows", "state"]],
    ["crates/ardia-engine-ipc/src/lib.rs", ["engine-ipc-pool", "engine-ipc"]],
  ];
  assert.deepEqual(suites.filter((suite) => suite.proofs).map((suite) => suite.name).sort(), divided.map(([, [named]]) => named).sort());
  for (const [entry, parts] of divided) {
    const all = reachableHarnesses(REPO, entry).harnesses.map((found) => found.name);
    const ran = parts.flatMap((name) => suiteHarnesses(suites.find((suite) => suite.name === name)).harnesses.map((found) => found.name));
    assert.deepEqual(ran.sort(), all.sort(), entry);
    assert.equal(new Set(ran).size, ran.length, `${entry} runs a proof twice`);
    assert.deepEqual(affectedSuites([entry]).map((suite) => suite.name).filter((name) => parts.includes(name)), parts);
  }
});

test("a part asks Kani for exactly its own proofs", () => {
  const { args } = kaniCommand({ name: "slow", packages: ["ardia-a"] }, { exact: ["proofs::slow", "proofs::other"] });
  assert.deepEqual(args.slice(args.indexOf("--exact")), ["--exact", "--harness", "proofs::slow", "--harness", "proofs::other"]);
});

test("suites that share a batch share a job, and every suite is in one", () => {
  assert.deepEqual(ciJobs([{ name: "a" }, { name: "b", batch: "small" }, { name: "c", batch: "small" }]), [
    { name: "a", suites: "a" },
    { name: "small", suites: "b c" },
  ]);
  const { suites } = readRegistry();
  assert.deepEqual(ciJobs(suites).flatMap((job) => job.suites.split(" ")).sort(), suites.map((suite) => suite.name).sort());
});

test("the workflow installs the registry's Kani and starts on every folder a proof can live in", () => {
  const text = readFileSync(join(REPO, ".github/workflows/kani.yml"), "utf8");
  const workflow = YAML.parse(text);
  assert.equal(workflow.env.KANI_VERSION, readRegistry().kani);
  assert.ok(workflow.on.schedule.length, "every suite runs on a schedule");
  const planCheckouts = workflow.jobs.plan.steps.filter((step) => String(step.uses).startsWith("actions/checkout@"));
  assert.equal(planCheckouts.length, 3, "plan uses sparse checkout on pull_request, full checkout on schedule/dispatch, and the default branch's reuse scripts on pull_request");
  const [prCheckout, reuseCheckout] = planCheckouts.filter((step) => step.if === "github.event_name == 'pull_request'");
  const fullCheckout = planCheckouts.find((step) => step.if === "github.event_name != 'pull_request'");
  assert.ok(prCheckout && fullCheckout && reuseCheckout);
  assert.deepEqual([prCheckout.with.ref, prCheckout.with.path], [undefined, undefined]);
  assert.deepEqual([reuseCheckout.with.ref, reuseCheckout.with.path], ["${{ github.event.repository.default_branch }}", "default-branch"]);
  assert.equal(prCheckout.with["fetch-depth"], 2);
  assert.equal(prCheckout.with.filter, "blob:none");
  assert.equal(prCheckout.with["sparse-checkout-cone-mode"], false);
  assert.equal(fullCheckout.with.filter, "blob:none");
  assert.equal(fullCheckout.with["sparse-checkout"], undefined, "scheduled and dispatched runs check out every tracked source for coverage");
  const planSparse = prCheckout.with["sparse-checkout"].trim().split("\n").map((line) => line.trim());
  assert.deepEqual(planSparse, [
    "/Cargo.toml",
    "/Cargo.lock",
    "/crates/",
    "/packages/core-rs/",
    "/third_party/gpui/",
    "/scripts/ci/kani*",
    "/scripts/lib/cargo-path.sh",
    "/.github/workflows/kani.yml",
  ]);
  const inPlanSparse = (path) =>
    planSparse.some((entry) => {
      const clean = entry.replace(/^\//, "");
      if (clean.endsWith("/")) return path.startsWith(clean);
      if (clean.endsWith("*")) return path.startsWith(clean.slice(0, -1));
      return path === clean;
    });
  for (const suite of readRegistry().suites) {
    const { harnesses, inputs } = suiteHarnesses(suite);
    for (const path of [...inputs, ...harnesses.map((found) => found.file)]) {
      assert.ok(inPlanSparse(path), `plan sparse-checkout must include ${path} for suite ${suite.name}`);
    }
  }
  const folders = workflow.on.pull_request.paths.filter((path) => path.endsWith("/**")).map((path) => path.slice(0, -2));
  const outside = declaredHarnesses(REPO, trackedFiles()).filter(({ file }) => !folders.some((folder) => file.startsWith(folder)));
  assert.deepEqual(outside, []);
  const proveSteps = workflow.jobs.prove.steps;
  const proveCheckout = proveSteps.find((step) => String(step.uses).startsWith("actions/checkout@"));
  assert.equal(proveCheckout.with.filter, "blob:none");
  const sparseLines = proveCheckout.with["sparse-checkout"].trim().split("\n").map((line) => line.trim());
  for (const required of [
    "/crates/",
    "/engine/ardiacore/src/ardia/core/",
    "/engine/ardiacore-desktop/src/ardia/desktop/renderer/favicon_links.js",
    "/engine/chromium/src/chrome/browser/ardia/",
    "/packages/core-rs/",
    "/scripts/lib/cargo-path.sh",
    "/third_party/gpui/",
  ]) {
    assert.ok(sparseLines.includes(required), `prove sparse-checkout includes ${required}`);
  }
  const kaniCache = proveSteps.find((step) => step.id === "kani-cache");
  assert.equal(kaniCache.with.key, "kani-tool-v1-Linux-X64-${{ env.KANI_VERSION }}");
  const targetCache = proveSteps.find((step) => step.id === "target-cache");
  assert.equal(targetCache.with.path, "target/kani/${{ matrix.job.target_cache }}");
  assert.equal(targetCache.if, "matrix.job.target_cache != ''");
  const targetSave = proveSteps.find((step) => String(step.uses).startsWith("actions/cache/save@") && step.with?.path === "target/kani/${{ matrix.job.target_cache }}");
  assert.ok(targetSave, "configured suites save their lean target cache on main");
  assert.match(String(targetSave.if), /matrix\.job\.save_target_cache/);
  assert.match(String(targetSave.if), /github\.ref == 'refs\/heads\/main'/);
  const cargoSave = proveSteps.findIndex((step) => String(step.uses).startsWith("actions/cache/save@") && String(step.with.key).startsWith("kani-cargo-"));
  const fetchAll = proveSteps[cargoSave - 1];
  assert.match(fetchAll.run, /^cargo fetch --locked\ncargo fetch --locked --manifest-path packages\/core-rs\/Cargo\.toml$/m, "the job that saves the crates holds both lockfiles' crates");
  assert.equal(fetchAll.if, proveSteps[cargoSave].if);
  const cratesSavedBy = String(fetchAll.if).match(/matrix\.job\.name == '([^']+)'/)?.[1];
  assert.ok(ciJobs(readRegistry().suites).some((job) => job.name === cratesSavedBy), "one job saves the crates, so a small suite can't win the key with its own few");
  const install = proveSteps.find((step) => step.name === "Install Kani");
  assert.equal(install.if, "steps.kani-cache.outputs.cache-hit != 'true'");
  const suites = readRegistry().suites;
  const targetArg = (suite) => {
    const { args } = kaniCommand(suite);
    return args[args.indexOf("--target-dir") + 1];
  };
  const jobsByName = new Map(ciJobs(suites).map((job) => [job.name, job]));
  for (const [part, rest] of [["desktop-transitions-glass", "desktop-transitions"], ["state-windows", "state"], ["engine-ipc-pool", "engine-ipc"]]) {
    const [partSuite, restSuite] = [part, rest].map((name) => suites.find((suite) => suite.name === name));
    assert.equal(targetArg(partSuite), targetArg(restSuite));
    assert.deepEqual([jobsByName.get(rest).target_cache, jobsByName.get(rest).save_target_cache], [rest, true]);
    assert.deepEqual([jobsByName.get(part).target_cache, jobsByName.get(part).save_target_cache], [rest, false]);
  }
  assert.equal(jobsByName.get("sync-merge").target_cache, "sync-merge");
  assert.equal(jobsByName.get("sync-merge").save_target_cache, true);
  assert.equal(jobsByName.get("sync-adapters").target_cache, "sync-adapters");
  assert.equal(jobsByName.get("sync-adapters").save_target_cache, true);
  assert.equal(jobsByName.get("webkit").target_cache, "webkit");
  assert.equal(jobsByName.get("webkit").save_target_cache, true);
  assert.throws(() => ciJobs([{ name: "a", batch: "x", targetCache: "one" }, { name: "b", batch: "x", targetCache: "two" }]), /mixes targetCache/);
  const cachesWorkflow = readFileSync(join(REPO, ".github/workflows/caches.yml"), "utf8");
  for (const suite of suites.filter((entry) => entry.targetCache)) {
    assert.equal(targetArg(suite), `target/kani/${suite.targetCache}`, `${suite.name} targetDir matches targetCache`);
  }
  for (const prefix of ["kani-tool-v1-", "kani-cargo-v2-", "kani-target-v1-"]) {
    assert.ok(cachesWorkflow.includes(`--drop-prefix ${prefix}`), `caches.yml drops ${prefix}`);
  }
});

test("each suite builds one command, and only its own scope", () => {
  for (const suite of readRegistry().suites) {
    assert.equal([suite.file, suite.manifest, suite.packages].filter(Boolean).length, 1, `${suite.name} names one kind of target`);
    assert.ok(suiteHarnesses(suite).harnesses.length, `${suite.name} has proofs`);
    const { command, args } = kaniCommand(suite);
    assert.equal(command, suite.file ? "kani" : "cargo");
    assert.ok(args.includes("--target-dir"));
  }
  const byName = new Map(readRegistry().suites.map((suite) => [suite.name, suite]));
  assert.equal(byName.get("state").jobs, 4);
  assert.equal(byName.get("desktop-transitions").jobs, 4);
  assert.equal(byName.get("desktop-transitions-glass").jobs, 4);
  assert.equal(byName.get("sync-core").jobs, 4);
  assert.equal(byName.get("engine-ipc").jobs, 4);
  assert.equal(byName.get("engine-ipc-pool").jobs, 4);
  assert.equal(byName.get("profile").jobs, 2);
});

test("runSuites runs distinct targetDirs in parallel, serializes shared targetDirs, and keeps summary order deterministic", async (t) => {
  const root = tree(t, {
    [REGISTRY]: JSON.stringify({
      suites: [
        { name: "slow-a", file: "a.rs" },
        { name: "shared-1", file: "s1.rs", targetDir: "target/kani/shared" },
        { name: "shared-2", file: "s2.rs", targetDir: "target/kani/shared" },
        { name: "fast-b", file: "b.rs" },
      ],
    }),
  });
  const summaryPath = join(root, "summary.md");
  const gates = Object.fromEntries(
    ["slow-a", "shared-1", "shared-2", "fast-b"].map((name) => {
      let release;
      const promise = new Promise((resolve) => {
        release = resolve;
      });
      return [name, { promise, release }];
    }),
  );
  const started = [];
  let active = 0;
  let maxActive = 0;
  let sharedActive = 0;
  let maxSharedActive = 0;
  const flush = () => new Promise((resolve) => setImmediate(resolve));
  const run = runSuites(
    ["slow-a", "shared-1", "shared-2", "fast-b"],
    { summary: summaryPath },
    root,
    {
      concurrency: 3,
      runner: async (name, opts) => {
        assert.equal(opts.buffer, true);
        started.push(name);
        active += 1;
        maxActive = Math.max(maxActive, active);
        if (name.startsWith("shared-")) {
          sharedActive += 1;
          maxSharedActive = Math.max(maxSharedActive, sharedActive);
        }
        await gates[name].promise;
        if (name.startsWith("shared-")) sharedActive -= 1;
        active -= 1;
        return { summaryMarkdown: `### Kani: ${name}\n`, error: null };
      },
    },
  );
  await flush();
  assert.deepEqual(started, ["slow-a", "shared-1", "fast-b"]);
  gates["fast-b"].release();
  await flush();
  assert.deepEqual(started, ["slow-a", "shared-1", "fast-b"]);
  gates["shared-1"].release();
  await flush();
  assert.deepEqual(started, ["slow-a", "shared-1", "fast-b", "shared-2"]);
  gates["shared-2"].release();
  gates["slow-a"].release();
  await run;
  assert.equal(maxActive, 3);
  assert.equal(maxSharedActive, 1);
  assert.equal(
    readFileSync(summaryPath, "utf8"),
    "### Kani: slow-a\n### Kani: shared-1\n### Kani: shared-2\n### Kani: fast-b\n",
  );
});

test("runSuites writes summaries and collects all failures in suite order", async (t) => {
  const root = tree(t, {
    [REGISTRY]: JSON.stringify({
      suites: [
        { name: "first", file: "a.rs" },
        { name: "second", file: "b.rs" },
      ],
    }),
  });
  const summaryPath = join(root, "summary.md");
  let releaseFirst;
  const firstGate = new Promise((resolve) => {
    releaseFirst = resolve;
  });
  const run = runSuites(["first", "second"], { summary: summaryPath }, root, {
    concurrency: 2,
    runner: async (name) => {
      if (name === "first") {
        await firstGate;
        return { summaryMarkdown: "### first\n", error: "first failed" };
      }
      releaseFirst();
      return { summaryMarkdown: "### second\n", error: "second failed" };
    },
  });
  await assert.rejects(run, /^Error: first failed\nsecond failed$/);
  assert.equal(readFileSync(summaryPath, "utf8"), "### first\n### second\n");
});

test("kani.yml gates non-blocking suites on unlabelled PRs and runs all suites on land, full-ci and schedule", () => {
  assert.deepEqual([...PR_BLOCKING_SUITES].sort(), ["desktop-transitions", "desktop-transitions-glass", "state"]);
  const text = readFileSync(join(REPO, ".github/workflows/kani.yml"), "utf8");
  assert.match(text, /types: \[opened, synchronize, reopened, labeled\]/);
  assert.match(text, /scope\+=\(--pr-blocking\)/);
  assert.match(text, /\*'"land"'\* \| \*'"full-ci"'\*\)/);
});
