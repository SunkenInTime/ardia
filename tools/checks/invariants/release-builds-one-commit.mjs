import assert from "node:assert/strict";
import { test } from "node:test";
import { workflows } from "../../../scripts/ci/workflows.mjs";

const PLATFORMS = ["_os-macos", "_os-linux", "_os-windows"];
const PICKED = "${{ needs.generalized-tests.outputs.source_sha }}";
const isCheckout = (step) => step.uses?.startsWith("actions/checkout@");
const needs = (job) => [job.needs ?? []].flat();
const GIT = /\bgit((?:\s+(?:(?:-[cC]|--git-dir|--work-tree|--namespace|--config-env)(?:=|\s+)(?:"[^"]*"|'[^']*'|[^\s"'])+|--?[\w-]+(?:=(?:"[^"]*"|'[^']*'|[^\s"'])+)?))*)\s+([a-z][\w-]*)/g;
const FOLDER = /\s(?:-C|--git-dir|--work-tree)(?:=|\s+)((?:"[^"]*"|'[^']*'|[^\s"'])+)/g;
const MOVES = new Set(["checkout", "switch", "reset", "restore", "pull", "merge", "rebase"]);
const gitCommands = (run) =>
  [...run.matchAll(GIT)].map(({ 1: options, 2: name, index }) => ({ name, index, folders: [...options.matchAll(FOLDER)].map((match) => match[1]) }));
const movesCheckout = (run) =>
  gitCommands(run).some(({ name, folders }) => MOVES.has(name) && !(folders.length === 1 && folders[0] === '"$RUNNER_TEMP/metadata"'));

function runsOnlyReleaseScripts(run) {
  const added = gitCommands(run).find(({ name }) => name === "worktree");
  if (!added) return true;
  const before = run.slice(0, added.index).split(/\bcd\b/)[0];
  const anchored = [...before.matchAll(/^(\w+)="\$PWD\/scripts\/[\w/-]+\.mjs"$/gm)];
  const names = anchored.map((match) => match[1]).filter((name) => run.split(`${name}=`).length === 2);
  const rest = anchored.reduce((text, [line]) => text.replace(line, ""), run);
  return !rest.includes("scripts/") && [...run.matchAll(/\bnode\s+(\S+)/g)].every(([, script]) => names.some((name) => script === `"$${name}"`));
}

function problems({ release, ...platforms }) {
  const found = [];
  const check = (ok, message) => ok || found.push(message);
  for (const [name, { on, jobs }] of Object.entries(platforms)) {
    check(on.workflow_call.inputs.ref?.default === "", `${name} takes an optional ref`);
    for (const [id, { steps }] of Object.entries(jobs))
      for (const step of steps.filter(isCheckout)) check(step.with?.ref === "${{ inputs.ref }}", `${name}/${id} checks out inputs.ref`);
  }
  const { "generalized-tests": picks, "windows-signpath": signpath, ...jobs } = release.jobs;
  check(signpath.if.includes("inputs.commit == ''"), "SignPath, which builds main, refuses commit");
  check(picks.outputs.source_sha === "${{ steps.source.outputs.source_sha }}", "generalized-tests outputs the picked commit");
  const at = (match) => picks.steps.findIndex(match);
  const [checkout, source, moved] = [at(isCheckout), at(({ id }) => id === "source"), at(({ run }) => run?.startsWith("git checkout --force --detach"))];
  check(checkout === 0 && source > checkout && moved === source + 1, "generalized-tests picks the commit, then checks it out");
  check(picks.steps[moved]?.run === 'git checkout --force --detach "$SOURCE_SHA"' && picks.steps[moved]?.env.SOURCE_SHA === "${{ steps.source.outputs.source_sha }}", "generalized-tests checks out the picked commit");
  check(picks.steps.find(({ id }) => id === "plan")?.env.SOURCE_SHA === "${{ steps.source.outputs.source_sha }}", "generalized-tests looks up the picked commit's CI");
  picks.steps.forEach((step, index) => {
    const repository = step.uses?.startsWith("./") || /\bscripts\//.test(step.run ?? "");
    check(!repository || index === source || index > moved, `generalized-tests runs ${step.name ?? step.uses} on the picked commit`);
    check(!isCheckout(step) || index === checkout, "generalized-tests checks out once");
  });
  for (const { name, run = "" } of jobs.publish.steps) {
    const text = run.replaceAll("\\\n", " ");
    check(!movesCheckout(text), `publish stays on the picked commit in ${name}`);
    check(runsOnlyReleaseScripts(text), `publish runs only the picked commit's scripts in ${name}`);
  }
  for (const [id, job] of Object.entries(jobs)) {
    const refs = job.uses ? [job.with?.ref] : job.steps.filter(isCheckout).map((step) => step.with?.ref);
    for (const ref of refs) check(ref === PICKED, `release/${id} builds the picked commit`);
    check(!refs.length || needs(job).includes("generalized-tests"), `release/${id} can read the picked commit`);
  }
  for (const [name, workflow] of Object.entries({ release, ...platforms }))
    check(!/github\.sha|GITHUB_SHA/i.test(JSON.stringify(workflow)), `${name} never reads the dispatched commit`);
  return found;
}

const real = () => structuredClone(Object.fromEntries(["release", ...PLATFORMS].map((name) => [name, workflows[name]])));

test("every release job builds, signs, tests and tags the commit generalized-tests picked, not main's newest one", () => {
  assert.deepEqual(problems(real()), []);
});

test("the release commit check catches each way back to the dispatched commit", () => {
  const broken = (change) => {
    const files = real();
    change(files);
    return problems(files);
  };
  for (const name of PLATFORMS)
    for (const [id, { steps }] of Object.entries(workflows[name].jobs))
      steps.forEach((step, index) => {
        if (isCheckout(step)) assert.deepEqual(broken((files) => delete files[name].jobs[id].steps[index].with.ref), [`${name}/${id} checks out inputs.ref`]);
      });
  for (const id of ["macos", "linux", "windows"]) assert.deepEqual(broken(({ release }) => delete release.jobs[id].with.ref), [`release/${id} builds the picked commit`]);
  for (const id of ["perf-gate", "publish"]) {
    assert.deepEqual(broken(({ release }) => delete release.jobs[id].steps.find(isCheckout).with.ref), [`release/${id} builds the picked commit`]);
    assert.deepEqual(broken(({ release }) => (release.jobs[id].needs = ["macos"])), [`release/${id} can read the picked commit`]);
  }
  assert.deepEqual(broken(({ release }) => (release.jobs.publish.env.TAG_SHA = "${{ github.sha }}")), ["release never reads the dispatched commit"]);
  const plan = (release) => release.jobs["generalized-tests"].steps.find(({ id }) => id === "plan");
  for (const other of ["${{ github.workflow_sha }}", "${{ inputs.commit }}", undefined])
    assert.deepEqual(broken(({ release }) => (plan(release).env.SOURCE_SHA = other)), ["generalized-tests looks up the picked commit's CI"]);
  const site = "Update Nix pins and site downloads";
  const siteStep = (from, to) =>
    broken(({ release }) => {
      const step = release.jobs.publish.steps.find(({ name }) => name === site);
      assert.ok(step.run.includes(from), from);
      step.run = step.run.replace(from, () => to);
    });
  const fetched = "git fetch origin main\n";
  for (const command of [
    "git checkout --force --detach FETCH_HEAD",
    "git -c core.hooksPath=/dev/null checkout --force --detach FETCH_HEAD",
    'git -c "core.hooksPath=/dev/null" -c user.name="a b" switch --detach FETCH_HEAD',
    "git -c core.hooksPath=/dev/null \\\n  checkout FETCH_HEAD",
    "git --no-pager checkout FETCH_HEAD",
    'git -C "$GITHUB_WORKSPACE" checkout FETCH_HEAD',
    'git -C "$RUNNER_TEMP/metadata" -C "$GITHUB_WORKSPACE" checkout FETCH_HEAD',
    'git -C "$RUNNER_TEMP/metadata" --work-tree="$PWD" checkout FETCH_HEAD',
    "git -c core.hooksPath=/dev/null pull origin main",
  ])
    assert.deepEqual(siteStep(fetched, `${fetched}${command}\n`), [`publish stays on the picked commit in ${site}`], command);
  const call = 'node "$validated"';
  for (const [from, to] of [
    [call, "node scripts/release/site-version.mjs"],
    [call, "node ./scripts/release/site-version.mjs"],
    [call, 'node "$site/scripts/release/site-version.mjs"'],
    [call, 'node "$PWD/scripts/release/site-version.mjs"'],
    [call, 'node "$other"'],
    [call, `node --import ./hook.mjs "$validated"`],
    [call, `bash scripts/release/feed.sh && ${call}`],
    ['validated="$PWD/', 'validated="$site/'],
    ['validated="$PWD/', 'cd "$RUNNER_TEMP/site"\nvalidated="$PWD/'],
    [fetched, `${fetched}validated="$site/version.mjs"\n`],
  ])
    assert.deepEqual(siteStep(from, to), [`publish runs only the picked commit's scripts in ${site}`], to);
  assert.ok(broken(({ release }) => release.jobs["generalized-tests"].steps.splice(3, 1)).length > 0, "no switch to the picked commit");
  assert.ok(broken(({ release }) => release.jobs["generalized-tests"].steps.splice(1, 0, { uses: "./.github/actions/checks" })).length > 0, "checks before the switch");
});
