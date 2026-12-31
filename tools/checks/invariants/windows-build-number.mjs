import assert from "node:assert/strict";
import { test } from "node:test";
import { workflows } from "../../../scripts/ci/workflows.mjs";
import { read } from "../../../scripts/lib/gpui-source.mjs";
import { versionSettings } from "../../../scripts/release/preflight.mjs";

const HIGHEST_COMMIT_COUNT_BUILD = 14_460;
const STAMPS_BUILD = /(?:^|\s)-Build\s|^\s*Build\s*=/m;

const wrongBuilds = (jobs) =>
  Object.entries(jobs).flatMap(([id, { steps = [] }]) => {
    const runs = steps.map(({ run }) => run ?? "");
    if (!runs.some((run) => STAMPS_BUILD.test(run))) return [];
    return runs.some((run) => run.includes("ARDIA_BUILD")) && !runs.some((run) => /\brev-list\b/.test(run)) ? [] : [id];
  });

test("every packaged Windows app takes its build from ARDIA_BUILD, the number the Mac feed and preflight compare", () => {
  const assemble = { run: "scripts/build/windows/assemble.ps1 -Build $build -Shippable" };
  assert.deepEqual(wrongBuilds({ package: { steps: [{ run: "$build = git rev-list --count HEAD" }, assemble] } }), ["package"]);
  assert.deepEqual(wrongBuilds({ package: { steps: [{ run: "$params = @{\n  Build = $env:BUILD\n}" }] } }), ["package"]);
  assert.deepEqual(wrongBuilds({ package: { steps: [{ run: "$build = $project.ARDIA_BUILD" }, assemble] } }), []);
  const { jobs } = workflows["_os-windows"];
  assert.ok(Object.values(jobs).some(({ steps }) => steps.some(({ run }) => STAMPS_BUILD.test(run ?? ""))), "_os-windows stamps a build");
  assert.deepEqual(wrongBuilds(jobs), []);
});

test("ARDIA_BUILD stays above every build Windows apps were stamped with while they counted commits (#20274)", () => {
  const { count, distinct } = versionSettings(read("version.env"), "ARDIA_BUILD");
  assert.equal(count, 1);
  assert.ok(Number(distinct[0]) > HIGHEST_COMMIT_COUNT_BUILD, `ARDIA_BUILD ${distinct[0]} would strand installed Windows apps, which only take a higher build`);
});
