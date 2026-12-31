import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import "../lib/scratch-git.mjs";
import { testFolder } from "../lib/test-folder.mjs";
import { workflows } from "./workflows.mjs";

const { "generalized-tests": plan, publish, ...others } = workflows.release.jobs;
const checkoutOf = (job) => job.steps.find(({ uses }) => uses?.startsWith("actions/checkout@")).with;
const named = (job, name) => job.steps.find((step) => step.name === name);

test("the release plan reads main's checks instead of running them again", () => {
  assert.equal(plan["runs-on"], "ubuntu-24.04");
  assert.deepEqual(plan.steps.filter(({ uses }) => uses?.startsWith("./")), []);
  assert.doesNotMatch(JSON.stringify(plan.steps), /cargo|pnpm|rust-env|rust-cache/);
  const gate = plan.steps.find(({ id }) => id === "plan");
  assert.equal(gate.if, undefined, "a promotion and a dry run both need green checks");
  assert.equal(gate["continue-on-error"], undefined);
  assert.equal(plan["continue-on-error"], undefined);
  for (const [id, job] of Object.entries(others)) if (id !== "windows-signpath") assert.ok([job.needs].flat().includes("generalized-tests"), id);
});

test("the release plan stops unless each workflow it relies on is green on the release commit", () => {
  const dir = testFolder("release-plan-gate-");
  writeFileSync(join(dir, "node"), "#!/bin/bash\n", { mode: 0o755 });
  writeFileSync(join(dir, "gh"), `#!/bin/bash
[[ "$2" == *"branch=main&event=push&head_sha=picked&"* ]] || exit 1
case "$2" in
  */ci.yml/*) reply=$CI_REPLY ;;
  */verify-formal.yml/*) reply=$FORMAL_REPLY ;;
  */engine.yml/*) reply=$ENGINE_REPLY ;;
  *) exit 1 ;;
esac
printf '%b\\n' "$reply"
`, { mode: 0o755 });
  const { run } = plan.steps.find(({ id }) => id === "plan");
  const status = (replies = {}) => spawnSync("bash", ["-c", run], {
    cwd: dir,
    encoding: "utf8",
    env: { ...process.env, PATH: `${dir}:${process.env.PATH}`, VERSION: "1.2.3", DRY_RUN: "true", SOURCE_SHA: "picked", GITHUB_REPOSITORY: "example/test", CI_REPLY: green, FORMAL_REPLY: green, ENGINE_REPLY: green, ...replies },
  }).status;
  const green = "1\\tcompleted\\tsuccess";
  assert.equal(status(), 0);
  assert.equal(status({ FORMAL_REPLY: "", ENGINE_REPLY: "" }), 0, "both are path filtered on main");
  for (const reply of ["", "1\\tqueued\\t", "1\\tin_progress\\t", "1\\tcompleted\\tfailure", "1\\tcompleted\\tcancelled", "1\\tcompleted\\tskipped"])
    assert.equal(status({ CI_REPLY: reply }), 1, `ci.yml ${reply}`);
  for (const name of ["FORMAL_REPLY", "ENGINE_REPLY"])
    for (const reply of ["1\\tin_progress\\t", "1\\tcompleted\\tfailure", "1\\tcompleted\\tcancelled"]) assert.equal(status({ [name]: reply }), 1, `${name} ${reply}`);
});

test("main's CI still runs everything the release plan no longer repeats", () => {
  const { on, jobs } = workflows.ci;
  assert.deepEqual(on.push, { branches: ["main"] }, "a path filter would leave commits without a run");
  for (const id of ["checks", "root-tests"]) assert.equal(jobs[id].if, "needs.gate.outputs.run == 'true'", id);
  for (const id of ["rust-build", "rust-tests", "rust-verify", "rust-lint"]) assert.equal(jobs[id].if, "needs.gate.outputs.run == 'true' && needs.gate.outputs.rust == 'true'", id);
  for (const [id, job] of Object.entries(jobs)) {
    assert.equal(job["continue-on-error"], undefined, id);
    for (const step of job.steps ?? []) assert.equal(step["continue-on-error"], undefined, id);
  }
  assert.ok(jobs.checks.steps.some(({ uses }) => uses === "./.github/actions/checks"));
  assert.ok(jobs["root-tests"].steps.some(({ run, env }) => run?.includes("select-root-tests.mjs --run") && env.FULL_CI === "true"));
  assert.match(JSON.stringify(jobs["rust-lint"].steps), /cargo clippy --locked --workspace.*core-smoke\.sh/);
});

test("the release plan fetches history only when it has to find another commit", () => {
  const depth = checkoutOf(plan)["fetch-depth"];
  const expression = /^\$\{\{(.+)\}\}$/.exec(String(depth))?.[1] ?? String(depth);
  const evaluate = new Function("inputs", `return ${expression};`);
  const sha = "a".repeat(40);
  assert.equal(evaluate({ commit: "", from_run: "" }), 1);
  assert.equal(evaluate({ commit: sha, from_run: "" }), 0);
  assert.equal(evaluate({ commit: "", from_run: "42" }), 0);
  assert.equal(evaluate({ commit: sha, from_run: "42" }), 0);
});

test("publish bundles the engine source, tags and updates main from a checkout without history", () => {
  const dir = testFolder("release-shallow-publish-");
  const [origin, seed, work, bin, temp] = ["origin", "seed", "work", "bin", "temp"].map((name) => join(dir, name));
  for (const path of [seed, work, bin, temp]) mkdirSync(path);
  const env = {
    ...process.env, PATH: `${bin}:${process.env.PATH}`, RUNNER_TEMP: temp, VERSION: "1.2.3-nightly.1",
    GIT_AUTHOR_NAME: "release", GIT_AUTHOR_EMAIL: "release@example.invalid", GIT_COMMITTER_NAME: "release", GIT_COMMITTER_EMAIL: "release@example.invalid",
  };
  const attempt = (cwd, command, args, extra = {}) => spawnSync(command, args, { cwd, encoding: "utf8", env: { ...env, ...extra } });
  const git = (cwd, ...args) => {
    const result = attempt(cwd, "git", args);
    assert.equal(result.status, 0, result.stderr);
    return result.stdout.trim();
  };
  const save = (files) => {
    for (const [path, text] of Object.entries(files)) {
      mkdirSync(dirname(join(seed, path)), { recursive: true });
      writeFileSync(join(seed, path), text);
    }
    git(seed, "add", "-A");
    git(seed, "commit", "-qm", "change");
    return git(seed, "rev-parse", "HEAD");
  };
  git(seed, "init", "-q", "-b", "main");
  mkdirSync(join(seed, "scripts/build/windows"), { recursive: true });
  copyFileSync(fileURLToPath(new URL("../build/windows/engine-source.sh", import.meta.url)), join(seed, "scripts/build/windows/engine-source.sh"));
  const engine = save({ "engine/windows/helium-pins.ini": "[chromium]\nversion = 1.0\n[helium-chromium]\ntag = 2.0\n[helium-windows]\ntag = 3.0\n" });
  const released = save({
    "engine/windows/prebuilt.json": JSON.stringify({ source: engine }),
    "engine/windows/helium-pins.ini": "[chromium]\nversion = 9.0\n",
    "version.env": "ARDIA_BUILD=7\n",
    "README.md": "old\n",
    "packaging/nix/nightly.json": "old\n",
    "apps/site/src/data/release.json": "old\n",
    "scripts/release/site-version.mjs": 'import { writeFileSync } from "node:fs";\nwriteFileSync("packaging/nix/nightly.json", process.argv[2]);\n',
  });
  const newest = save({ "later.md": "later\n" });
  git(dir, "clone", "-q", "--bare", seed, origin);
  writeFileSync(join(bin, "gh"), '#!/bin/bash\nif [ "$1 $2" = "release view" ]; then echo "$RELEASE"; [ "$FOUND" = 1 ]; fi\n', { mode: 0o755 });
  writeFileSync(join(bin, "curl"), '#!/bin/bash\nwhile [ "$1" != -o ]; do shift; done\necho source > "$2"\n', { mode: 0o755 });
  writeFileSync(join(bin, "xz"), "#!/bin/bash\nexec cat\n", { mode: 0o755 });
  writeFileSync(join(bin, "sha256sum"), '#!/bin/bash\necho "digest  $1"\n', { mode: 0o755 });

  assert.equal(checkoutOf(publish)["fetch-depth"] ?? 1, 1);
  git(work, "init", "-q");
  git(work, "remote", "add", "origin", `file://${origin}`);
  git(work, "fetch", "-q", "--no-tags", "--depth=1", "origin", released);
  git(work, "checkout", "-q", "--detach", "FETCH_HEAD");
  assert.notEqual(attempt(work, "git", ["cat-file", "-e", engine]).status, 0, "the engine's source commit starts out missing");
  const step = (name, release = { RELEASE: "release not found" }) => {
    const { run, env: own } = named(publish, name);
    return attempt(work, "bash", ["-e", "-c", run], { ...own, TAG_SHA: released, ...release });
  };
  const passes = (name) => {
    const result = step(name);
    assert.equal(result.status, 0, `${name}: ${result.stdout}${result.stderr}`);
    return result.stdout;
  };

  assert.match(passes("Bundle the matching Windows engine source"), /Chromium 1\.0 with helium-chromium 2\.0 and helium-windows 3\.0/);
  passes("Tag the tested commit");
  assert.equal(git(origin, "rev-parse", "refs/tags/v1.2.3-nightly.1"), released);
  passes("Update Nix pins and site downloads");
  assert.equal(git(origin, "rev-parse", "main^"), newest);
  assert.equal(git(origin, "show", "main:packaging/nix/nightly.json"), "1.2.3-nightly.1");
  assert.equal(git(origin, "rev-list", "--count", "main"), "4", "main keeps its whole history");

  git(work, "tag", "-d", "v1.2.3-nightly.1");
  passes("Tag the tested commit");
  git(work, "tag", "-d", "v1.2.3-nightly.1");
  for (const release of [{ RELEASE: "https://example.invalid/v1.2.3-nightly.1", FOUND: "1" }, { RELEASE: "HTTP 502" }]) {
    const result = step("Tag the tested commit", release);
    assert.equal(result.status, 1, "a rerun never reaches uploads that could replace a release's files");
    assert.match(result.stdout, /^::error::.*(?:already has a release or a draft|couldn't check)/);
    assert.equal(git(work, "tag"), "");
  }
  git(origin, "tag", "-f", "v1.2.3-nightly.1", newest);
  assert.notEqual(step("Tag the tested commit").status, 0, "a published tag never moves");
  assert.equal(git(origin, "rev-parse", "refs/tags/v1.2.3-nightly.1"), newest);
});
