import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { requirePackage } from "../lib/packages.cjs";

const YAML = requirePackage("yaml");
const workflow = (name) => YAML.parse(readFileSync(new URL(`../../.github/workflows/${name}`, import.meta.url), "utf8"));
const { on, jobs } = workflow("windows.yml");
const linux = workflow("linux.yml").jobs;

const holds = (condition, context) => {
  const js = condition
    .replace(/^\$\{\{|\}\}$/g, "")
    .replaceAll("!cancelled()", "true")
    .replaceAll("always()", "true")
    .replace(/\bneeds\.([\w-]+)/g, 'needs["$1"]')
    .replace(/([!=])=(?!=)/g, "$1==");
  return Boolean(new Function("needs", "inputs", "github", `return (${js});`)(context.needs, context.inputs, context.github));
};

const runs = ({ event, build, version = "", fork = false, scope = {}, of = jobs }) => {
  const github = {
    event_name: event,
    repository: "ardia-browser/ardia",
    event: event === "pull_request" ? { pull_request: { head: { repo: { full_name: fork ? "someone/ardia" : "ardia-browser/ardia" } } } } : {},
  };
  const inputs = { ...(build === undefined ? {} : { build }), version };
  const outputs = { run: "true", full: "true", package_build: "true", arm64_build: "true", ...scope };
  const needs = {};
  const ran = [];
  for (const [id, job] of Object.entries(of)) {
    const wanted = [job.needs ?? []].flat();
    const seen = Object.fromEntries(wanted.map((name) => [name, needs[name]]));
    const result = holds(job.if, { needs: seen, inputs, github }) ? "success" : "skipped";
    needs[id] = { result, outputs };
    if (result === "success") ran.push(id);
  }
  return ran.sort();
};

const RELEASE = ["gpui-arm64", "gpui-arm64-build", "gpui-arm64-installer", "gpui-x64", "gpui-x64-build", "gpui-x64-installer", "gpui-x64-smoke", "identity", "source"];
const BUILDS = [...RELEASE.filter((id) => id !== "source" && !id.endsWith("-installer")), "gpui-arm64-update", "gpui-x64-update"].sort();

test("a pull request, a push to main and a release call run every Windows job, with or without the build choice", () => {
  assert.deepEqual(runs({ event: "pull_request" }), BUILDS);
  assert.deepEqual(runs({ event: "pull_request", fork: true }), ["gate", ...BUILDS].sort());
  assert.deepEqual(runs({ event: "push" }), BUILDS);
  assert.deepEqual(runs({ event: "workflow_call", version: "1.2.3" }), RELEASE);
  assert.deepEqual(runs({ event: "workflow_dispatch", build: "everything" }), BUILDS);
  assert.deepEqual(runs({ event: "workflow_dispatch", build: "" }), BUILDS);
  assert.deepEqual(runs({ event: "workflow_dispatch", build: "everything", version: "1.2.3" }), RELEASE);
});

test("each app choice runs only its own build", () => {
  const { options, default: byDefault } = on.workflow_dispatch.inputs.build;
  assert.deepEqual([options, byDefault], [["everything", "x64-app", "arm64-app"], "everything"]);
  assert.deepEqual(runs({ event: "workflow_dispatch", build: "x64-app" }), ["gpui-x64-build", "identity"]);
  assert.deepEqual(runs({ event: "workflow_dispatch", build: "arm64-app" }), ["gpui-arm64-build", "identity"]);
  assert.deepEqual(runs({ event: "workflow_dispatch", build: "x64-app", version: "1.2.3" }), ["gpui-x64-build", "identity"]);
  assert.deepEqual(runs({ event: "workflow_dispatch", build: "arm64-app", version: "1.2.3" }), ["gpui-arm64-build", "identity"]);
});

test("the app builds keep the artifact names the recorder downloads", () => {
  const uploads = (id) => jobs[id].steps.map((step) => step.with?.name).filter(Boolean);
  assert.ok(uploads("gpui-x64-build").includes("windows-x64-bins"));
  assert.ok(uploads("gpui-arm64-build").includes("windows-arm64-bins"));
});

const PLATFORMS = [
  { of: jobs, built: { "gpui-x64-build": "package_build", "gpui-x64": "package_build", "gpui-arm64-build": "arm64_build", "gpui-arm64": "arm64_build" } },
  { of: linux, built: { "gpui-x64": "package_build" } },
];

test("the update jobs run only with their installer checks", () => {
  for (const event of ["pull_request", "push"]) {
    assert.ok(!runs({ event, scope: { arm64_build: "false" } }).includes("gpui-arm64-update"));
    for (const scope of [{ full: "false" }, { package_build: "false", arm64_build: "false" }]) {
      assert.deepEqual(runs({ event, scope }).filter((id) => id.endsWith("-update")), []);
    }
  }
});

test("a change without platform files shows its builds as skipped, and only a clear no skips them", () => {
  for (const { of, built } of PLATFORMS) {
    for (const [id, output] of Object.entries(built)) {
      for (const event of ["pull_request", "push"]) {
        assert.ok(!runs({ event, of, scope: { [output]: "false" } }).includes(id), `${id} is skipped`);
        for (const answer of ["true", "", undefined]) assert.ok(runs({ event, of, scope: { [output]: answer } }).includes(id), `${id} runs when the answer is ${answer}`);
      }
      assert.ok(runs({ event: "workflow_call", version: "1.2.3", of, scope: { [output]: "false" } }).includes(id), `a release never skips ${id}`);
    }
  }
});

test("a build job that runs without a clear yes fails before anything else", () => {
  for (const { of, built } of PLATFORMS) {
    for (const [id, output] of Object.entries(built)) {
      const [first] = of[id].steps;
      assert.equal(of[id].env.PACKAGE_BUILD, `\${{ needs.identity.outputs.${output} }}`);
      assert.equal(first.if, "env.PACKAGE_BUILD != 'true'");
      const { status, stdout } = spawnSync("bash", ["-c", first.run], { encoding: "utf8" });
      assert.equal(status, 1);
      assert.match(stdout, /^::error::/);
    }
  }
});
