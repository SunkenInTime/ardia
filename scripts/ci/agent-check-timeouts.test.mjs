import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";
import { STUCK } from "../lib/stuck.mjs";

const YAML = requirePackage("yaml");
const workflow = YAML.parse(readFileSync(fileURLToPath(new URL("../../.github/workflows/agent-check.yml", import.meta.url)), "utf8"), { merge: true });
const { steps, "timeout-minutes": job } = workflow.jobs.run;
const minutes = (step) => step.wait
  ? steps.find(({ id, background }) => background && id === step.wait)?.["timeout-minutes"]
  : step["timeout-minutes"];
const named = (name) => steps.find((step) => step.name === name) ?? assert.fail(`no step called ${name}`);

test("every step of an agent run has its own time limit, so a hung one ends long before the job does (#17968)", () => {
  assert.deepEqual(steps.filter((step) => !(minutes(step) > 0)).map((step) => step.name ?? step.uses ?? step.run), [], "give it timeout-minutes");
  const command = named("Run");
  for (const step of steps.filter((step) => step !== command)) assert.ok(minutes(step) <= 20, `${step.name ?? step.uses ?? step.run}: only the command itself may take long`);
  const later = steps.slice(steps.indexOf(command) + 1).filter((step) => /pack|upload-artifact/.test(`${step.id} ${step.uses}`)).reduce((sum, step) => sum + minutes(step), 0);
  assert.ok(minutes(command) + later <= job, `a command that runs into its ${minutes(command)} minutes still has ${later} to return its files before the job's ${job} end`);
});

test("Blacksmith Macs install Metal during both Cargo restore paths and require success before Run", () => {
  const installer = ".agent-check-tools/scripts/ci/metal-toolchain.sh";
  const start = steps.findIndex((step) => step.run === installer);
  const checkout = steps.findIndex((step) => step.with?.path === ".agent-check-tools");
  assert.ok(checkout >= 0 && start > checkout, "start the installer from the workflow checkout");
  const metal = steps[start];
  assert.equal(metal.if, "inputs.runner == 'macos'");
  assert.equal(metal.background, true);
  assert.equal(minutes(metal), 15);
  assert.ok(metal.id && !metal["continue-on-error"]);
  const wait = steps.findIndex((step) => step.wait === metal.id);
  const restores = steps.filter((step) => step.uses?.startsWith("actions/cache/restore@") && step.with.key.includes("steps.cargo-cache."));
  assert.equal(restores.length, 2);
  for (const restore of restores) {
    assert.ok(start < steps.indexOf(restore) && steps.indexOf(restore) < wait, "overlap the workspace and legacy restores");
  }
  assert.ok(wait < steps.indexOf(named("Run")) && !steps[wait]["continue-on-error"]);
  assert.equal(named("Run").if, undefined, "Run requires the preceding steps to succeed");
  assert.ok(named("Toolchain").run.includes(`if [ "$RUNNER_OS" = macOS ] && [ "$AGENT_RUNNER" != macos ]; then ${installer}; fi`));
});

test("whoever started a run still waits when its command is stopped, so the files come back", () => {
  const read = (path) => readFileSync(fileURLToPath(new URL(`../../${path}`, import.meta.url)), "utf8");
  const waits = {
    "scripts/dev/agent/run": read("scripts/dev/agent/run").match(/ timeout=(\d+) /),
    "scripts/dev/agent/film-android": read("scripts/dev/agent/film-android").match(/"--timeout", "(\d+)"/),
    "scripts/dev/agent/film-gnome": read("scripts/dev/agent/film-gnome").match(/"--timeout", "(\d+)"/),
  };
  for (const [path, found] of Object.entries(waits)) assert.ok(found?.[1] / 60 >= minutes(named("Run")) + 30, `${path} waits ${found?.[1]} s: it needs the command's limit and 30 minutes to queue, set up and upload`);
});

test("a stalled checkout is dropped after 30 seconds, and the action tries again", () => {
  const checkouts = steps.filter((step) => step.uses?.startsWith("actions/checkout@"));
  assert.equal(checkouts.length, 2);
  for (const { env } of checkouts) {
    const said = spawnSync("git", ["config", "--get-regexp", "^http\\.lowspeed"], { encoding: "utf8", env: { PATH: process.env.PATH, ...env } });
    assert.equal(said.stdout, "http.lowspeedlimit 1000\nhttp.lowspeedtime 30\n", said.stderr);
  }
});

test("a download that hangs is stopped, with and without the timeout command", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "agent-check-timeouts-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  writeFileSync(join(dir, "gh"), "#!/bin/sh\nexec sleep 600\n");
  chmodSync(join(dir, "gh"), 0o755);
  const { run } = named("Download artifacts of other runs");
  assert.match(run, /limit 600 gh run download/);
  for (const has of ["", "command() { return 1; }\n"]) {
    const ran = spawnSync("bash", ["--norc", "-eo", "pipefail", "-c", has + run.replace("limit 600", "limit 1")], {
      encoding: "utf8", timeout: STUCK, env: { PATH: `${dir}:${process.env.PATH}`, RUNNER_TEMP: dir, GITHUB_REPOSITORY: "o/r", AGENT_DOWNLOAD_LIST: "7/some-app" },
    });
    assert.ok(ran.status > 0, `it fails: ${ran.status} ${ran.stderr}`);
  }
});
