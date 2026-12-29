import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { requirePackage } from "../lib/packages.cjs";

const YAML = requirePackage("yaml");
const read = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), "utf8");
const { on, jobs, concurrency } = YAML.parse(read(".github/workflows/linux.yml"));

const value = (expression, { needs = {}, inputs = {}, github = {}, steps = {} }) => {
  const js = expression
    .replace(/^\$\{\{|\}\}$/g, "")
    .replaceAll("!cancelled()", "true")
    .replaceAll("always()", "true")
    .replace(/\b(needs|steps)\.([\w-]+)/g, '$1["$2"]')
    .replace(/([!=])=(?!=)/g, "$1==");
  return new Function("needs", "inputs", "github", "steps", "startsWith", `return (${js});`)(needs, inputs, github, steps, (text, prefix) => text.startsWith(prefix));
};

const SUITES = ["deb", "rpm-fedora", "rpm-alma", "rpm-opensuse", "flatpak-ubuntu", "flatpak-fedora"];
const VERIFY = ["gpui-install", "gpui-reauth", "gpui-scripts", "gpui-verify", "gpui-verify-arm64"];

const runs = ({ event, cpu = "", build, version = "", drm = false, fork = false, scope = {} }) => {
  const github = {
    event_name: event,
    repository: "ardia-browser/ardia",
    event: event === "pull_request" ? { pull_request: { head: { repo: { full_name: fork ? "someone/ardia" : "ardia-browser/ardia" } } } } : {},
  };
  const inputs = { cpu, version, drm, ...(build === undefined ? {} : { build }) };
  const outputs = { run: "true", full: "true", package_build: "true", arm64_build: "true", main_thread_waits: event === "workflow_dispatch" ? "false" : "true", ...scope };
  const needs = {};
  for (const [id, job] of Object.entries(jobs)) {
    const seen = Object.fromEntries([job.needs ?? []].flat().map((name) => [name, needs[name]]));
    needs[id] = { result: value(job.if, { needs: seen, inputs, github }) ? "success" : "skipped", outputs };
  }
  return Object.keys(needs).filter((id) => needs[id].result === "success").sort();
};

const machines = (ids) => ids.flatMap((id) => {
  const { matrix } = jobs[id].strategy ?? {};
  return Array(matrix?.suite ? SUITES.length : matrix?.include?.length ?? 1).fill(id);
});

test("the app choice runs only identity and the chosen cpu's build, without the 8 verify and install machines", () => {
  const { type, options, default: byDefault } = on.workflow_dispatch.inputs.build;
  assert.deepEqual([type, options, byDefault], ["choice", ["everything", "app"], "everything"]);
  const event = "workflow_dispatch";
  for (const drm of [false, true]) {
    assert.deepEqual(runs({ event, cpu: "x64", build: "app", drm }), ["gpui-x64", "identity"]);
    assert.deepEqual(runs({ event, cpu: "arm64", build: "app", drm }), ["gpui-arm64", "identity"]);
  }
  const app = runs({ event, cpu: "x64", build: "app" });
  const skipped = machines(runs({ event, cpu: "x64", build: "everything" }).filter((id) => !app.includes(id)));
  assert.equal(skipped.filter((id) => id === "gpui-verify" || id === "gpui-install").length, 8);
  assert.deepEqual([...new Set(skipped)], ["gpui-install", "gpui-scripts", "gpui-verify"]);
});

test("a pull request, a push and a default dispatch keep every verify and install job", () => {
  const all = ["gpui-arm64", "gpui-x64", "identity", ...VERIFY].sort();
  assert.deepEqual(runs({ event: "pull_request" }), all);
  assert.deepEqual(runs({ event: "pull_request", fork: true }), ["gate", ...all].sort());
  assert.deepEqual(runs({ event: "push" }), all);
  for (const build of [undefined, "", "everything"]) {
    assert.deepEqual(runs({ event: "workflow_dispatch", cpu: "x64", build }), ["gpui-install", "gpui-scripts", "gpui-verify", "gpui-x64", "identity"]);
    assert.deepEqual(runs({ event: "workflow_dispatch", cpu: "arm64", build }), ["gpui-arm64", "gpui-scripts", "gpui-verify-arm64", "identity"]);
  }
});

test("a run with a version ignores the app choice, and a release call has no such choice", () => {
  assert.equal(on.workflow_call.inputs.build, undefined);
  const answers = ["true", "false", ""];
  for (const cpu of ["x64", "arm64"]) {
    for (const full of answers) for (const package_build of answers) for (const arm64_build of answers) {
      const scope = { full, package_build, arm64_build };
      const release = runs({ event: "workflow_call", cpu, version: "1.2.3", scope });
      for (const job of [`release-packages-${cpu}`, `release-native-${cpu}`, `release-assemble-${cpu}`]) assert.ok(release.includes(job), job);
      if (cpu === "x64") for (const job of ["gpui-scripts", "release-rpm-install", "release-flatpak-ubuntu", "release-flatpak-fedora"]) assert.ok(release.includes(job), job);
      for (const build of ["everything", "app"]) assert.deepEqual(runs({ event: "workflow_dispatch", cpu, version: "1.2.3", build, scope }), release);
    }
  }
});

test("an app run and a full run of the same branch never cancel each other", () => {
  const github = { event_name: "workflow_dispatch", ref: "refs/heads/topic", run_id: 1, workflow: "Linux", event: { pull_request: {} } };
  const group = (build) => concurrency.group.replace(/\$\{\{(.*?)\}\}/g, (_, expression) => value(expression, { github, inputs: { cpu: "x64", version: "", ...(build && { build }) } }));
  assert.notEqual(group("app"), group("everything"));
  assert.equal(group("everything"), group(undefined));
});

test("only a run that verifies packages looks up the engine history", () => {
  const { if: condition } = jobs.identity.steps.find((step) => step.id === "engine-history");
  const looks = (build) => value(condition, { steps: { depth: { outputs: { full: "true" } } }, inputs: { cpu: "x64", version: "", build } });
  assert.deepEqual(["app", "everything", undefined].map(looks), [false, true, true]);
});

test("each filming command starts only the build whose binaries the recorder downloads", () => {
  for (const path of ["scripts/agent/film-gnome", ".agents/guides/verification.md"]) {
    const commands = read(path).match(/scripts\/agent\/start-workflow linux\.yml(?: -R \{REPO\})? --ref \S+(?: -f \w+=\w+)+/g) ?? [];
    assert.ok(commands.length, `${path} says how to start a build`);
    for (const command of commands) {
      const inputs = Object.fromEntries([...command.matchAll(/ -f (\w+)=(\w+)/g)].map(([, name, chosen]) => [name, chosen]));
      for (const [name, chosen] of Object.entries(inputs)) assert.ok(on.workflow_dispatch.inputs[name].options.includes(chosen), `${path}: ${name}=${chosen}`);
      assert.deepEqual(runs({ event: "workflow_dispatch", ...inputs }), ["gpui-x64", "identity"], `${path}: ${command}`);
    }
  }
  const upload = jobs["gpui-x64"].steps.find((step) => step.with?.name === "linux-ci-bins-${{ env.CPU }}");
  assert.ok(upload);
  assert.ok(read("scripts/agent/film-gnome").includes(`BINS = "linux-ci-bins-${jobs["gpui-x64"].env.CPU}"`));
});
