import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";
import { STUCK } from "../lib/stuck.mjs";

const YAML = requirePackage("yaml");
const REPO = fileURLToPath(new URL("../../", import.meta.url));
const workflow = (name) => YAML.parse(readFileSync(join(REPO, ".github/workflows", name), "utf8")).jobs;
const linux = workflow("linux.yml");
const BUILDS = { "gpui-verify": "gpui-x64", "gpui-reauth": "gpui-x64", "gpui-install": "gpui-x64", "gpui-verify-arm64": "gpui-arm64" };
const at = (steps, match) => steps.findIndex(match);
const waits = (steps) => at(steps, (step) => step.env?.BINS);
const holds = (condition, { inputs = {}, outputs = {}, build = "success", env = {}, display = "X11" }) => {
  const result = (name) => ({ result: name.startsWith("gpui-") ? build : name === "gate" ? "skipped" : "success", outputs });
  const js = condition.replace(/^\$\{\{|\}\}$/g, "").replace(/!cancelled\(\)|(?<!!)success\(\)/g, "true").replace(/\b(needs|steps)\.([\w-]+)/g, '$1["$2"]').replace(/([!=])=(?!=)/g, "$1==");
  const jobs = new Proxy({}, { get: (_, name) => result(name) });
  const prep = { outcome: "success", outputs: { has_loader: "true", has_wayland: "true" } };
  return new Function("needs", "steps", "inputs", "env", "matrix", "github", `return Boolean(${js});`)(jobs, { prep, "ci-package": prep }, { cpu: "", version: "", ...inputs }, env, { display }, {});
};

test("every Linux check starts beside its build, sets itself up first and only then waits for the binaries", () => {
  for (const [id, build] of Object.entries(BUILDS)) {
    const { env, needs, steps, permissions, "timeout-minutes": limit } = linux[id];
    assert.deepEqual(needs, ["gate", "identity"], `${id} doesn't wait for ${build} to end`);
    assert.deepEqual(needs, linux[build].needs, `${id} becomes ready in the same moment as ${build}`);
    assert.equal(env.CPU, linux[build].env.CPU);
    assert.deepEqual(permissions, { contents: "read" }, `${id} spends no REST budget on waiting`);
    const wait = waits(steps);
    assert.ok(wait > 0, `${id} waits`);
    assert.ok(steps[wait + 1].uses.startsWith("actions/download-artifact@"));
    assert.match(steps[wait + 4].run, /linux-bins\.tar\.zst/);
    for (const step of steps.slice(wait + 1)) assert.doesNotMatch(step.uses ?? "", /checkout|cache\/restore|setup-node|tune-runner|actions\/ubo/, `${id} sets up before it waits`);
    for (const step of steps.slice(0, wait)) assert.doesNotMatch(step.run ?? "", /linux-bins|package\.py/, `${id} needs no binaries before it waits`);
    assert.ok(limit > Number(steps[wait].env.WAIT_MINUTES) + 40, `${id} keeps time for its checks after the longest wait`);
  }
});

test("a check runs exactly when its build does", () => {
  const answers = ["true", "false"];
  for (const [id, build] of Object.entries(BUILDS)) {
    for (const cpu of ["", "x64", "arm64"]) for (const version of ["", "1.2.3"]) for (const choice of ["everything", "app"]) {
      for (const package_build of answers) for (const arm64_build of answers) for (const full of answers) for (const main_thread_waits of answers) {
        const scope = { inputs: { cpu, version, build: choice }, outputs: { package_build, arm64_build, full, main_thread_waits } };
        const checks = holds(linux[id].if, scope);
        if (checks) assert.ok(holds(linux[build].if, scope), `${id} would wait for a ${build} that never starts: ${JSON.stringify(scope)}`);
        const wanted = package_build === "true" && version === "" && choice === "everything" && holds(linux[build].if, scope)
          && (id !== "gpui-install" || full === "true") && (id !== "gpui-reauth" || main_thread_waits === "true");
        assert.equal(checks, wanted, `${id}: ${JSON.stringify(scope)}`);
      }
    }
  }
});

test("a build that fails says so to the runners waiting for it, under a name only its own attempt uses", () => {
  assert.equal(linux.identity.outputs.started, "${{ steps.started.outputs.at }}");
  assert.equal(linux.identity.steps[0].id, "started");
  for (const [id, build] of Object.entries(BUILDS)) {
    const { env, with: { script } } = linux[id].steps[waits(linux[id].steps)];
    const [note, share] = linux[build].steps.slice(-2);
    assert.equal(note.if, "${{ !success() }}");
    assert.equal(share.if, "${{ !success() && steps.build-failed.outcome == 'success' }}");
    assert.equal(share.with.name, "linux-${{ env.CPU }}-build-failed-${{ github.run_attempt }}");
    assert.equal(env.BUILD_FAILED, share.with.name);
    assert.equal(env.BINS, linux[build].steps.find((step) => step.with?.name?.startsWith("linux-ci-bins-")).with.name);
    assert.equal(env.BUILT_SINCE, "${{ needs.identity.outputs.started }}");
    assert.equal(script, workflow("windows.yml")["gpui-x64"].steps.find((step) => step.env?.BINS).with.script, "windows-workflow-overlap.test.mjs runs this script");
  }
});

const checks = (id, main_thread_waits) => {
  const value = linux[id].env.CHECKS;
  return (value.startsWith("${{") ? new Function("needs", `return ${value.slice(3, -2)}`)({ identity: { outputs: { main_thread_waits } } }) : value).split(" ");
};

test("each display gets its smoke, login password and location checks once, and the recorder never has company", () => {
  for (const main_thread_waits of ["true", "false"]) {
    const scope = { inputs: { cpu: "x64" }, outputs: { package_build: "true", main_thread_waits } };
    const run = ["gpui-verify", "gpui-reauth"].filter((id) => holds(linux[id].if, scope)).map((id) => checks(id, main_thread_waits));
    assert.deepEqual(run, main_thread_waits === "true" ? [["smoke", "waits"], ["reauth"]] : [["smoke", "reauth"]]);
  }
  assert.deepEqual(checks("gpui-verify-arm64", "true"), ["smoke", "reauth"]);
  assert.equal(linux["gpui-reauth"]["runs-on"], "ubuntu-24.04");
  assert.equal(linux["gpui-reauth"]["continue-on-error"], undefined, "a failed login password check fails the run");
  const { steps, strategy } = linux["gpui-verify"];
  for (const id of ["gpui-reauth", "gpui-verify-arm64"]) assert.deepEqual([linux[id].steps, linux[id].strategy], [steps, strategy]);
  const recorder = steps.find((step) => step.name?.startsWith("Main-thread waits ("));
  assert.match(recorder.if, /^\$\{\{ success\(\) && contains\(env\.CHECKS, 'waits'\) && /);
  assert.equal(steps.indexOf(recorder), at(steps, (step) => step.id === "smoke") + 1);
  const saves = steps.filter((step) => step.uses?.startsWith("actions/cache/save@")).map((step) => step.if);
  assert.equal(saves.length, 3);
  for (const save of [...saves, steps.find((step) => step.uses === "./.github/actions/ubo-seed").with.save]) assert.match(save, /env\.CHECKS != 'reauth'/, "the free runners never fill GitHub's cache");
});

test("the smoke step runs exactly the checks its job names, and refuses to pass with none", (t) => {
  const { run } = linux["gpui-verify"].steps.find((step) => step.id === "smoke");
  const mock = `
    sudo() { cat >/dev/null; }
    openssl() { echo fixture; }
    timeout() {
      case "$*" in *reauth-check*) echo reauth ;; *location-check*) echo location ;; *smoke-gpui*) echo smoke ;; esac >>"$RUNNER_TEMP/ran"
      [[ "$*" != *"$FAILS"* ]]
    }
  `;
  const ran = (CHECKS, SMOKE_DISPLAY, FAILS = "nothing") => {
    const dir = mkdtempSync(join(tmpdir(), "linux-checks-"));
    t.after(() => rmSync(dir, { recursive: true, force: true }));
    mkdirSync(join(dir, "linux"));
    for (const ext of ["tar.xz", "AppImage"]) writeFileSync(join(dir, "linux", `Ardia-test-linux-x64.${ext}`), "");
    const result = spawnSync("bash", ["--norc", "-c", mock + run], {
      encoding: "utf8", timeout: STUCK,
      env: { PATH: process.env.PATH, HOME: dir, RUNNER_TEMP: dir, GITHUB_STEP_SUMMARY: join(dir, "summary"), VERSION: "test", CPU: "x64", CHECKS, SMOKE_DISPLAY, FAILS,
        HAS_LOADER: "true", HAS_WAYLAND: "true", ENGINE_EXACT: "true", DRM_CHECK: "false" },
    });
    return [result.status, existsSync(join(dir, "ran")) ? readFileSync(join(dir, "ran"), "utf8").trim().split("\n").sort() : []];
  };
  assert.deepEqual(ran("smoke waits", "X11"), [0, ["smoke"]]);
  assert.deepEqual(ran("smoke waits", "Wayland"), [0, ["smoke"]]);
  assert.deepEqual(ran("reauth", "X11"), [0, ["location", "reauth"]]);
  assert.deepEqual(ran("reauth", "Wayland"), [0, ["reauth"]]);
  assert.deepEqual(ran("smoke reauth", "X11"), [0, ["location", "reauth", "smoke"]]);
  for (const check of ["reauth-check", "location-check"]) assert.equal(ran("reauth", "X11", check)[0], 1, `${check} blocks`);
  const [status, none] = ran("", "X11");
  assert.notEqual(status, 0);
  assert.deepEqual(none, []);
});
