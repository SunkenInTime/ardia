import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { parse as parseYaml } from "yaml";
import { RELEASE_KINDS, matchRelease, releaseSnapshot, resolveStages, type Jobs, type ReleaseKind, type Run } from "./releaseStatus.js";

type Values = Record<string, unknown>;
type WorkflowName = ReleaseKind["workflow"];

interface WorkflowJob {
  name?: string;
  needs?: string | string[];
  if?: string;
  uses?: string;
  strategy?: { matrix: Record<string, string> };
  outputs?: Record<string, string>;
  with?: Values;
  steps?: WorkflowJob[];
}

interface WorkflowFile {
  "run-name": string;
  on: { workflow_dispatch: { inputs: Record<string, { default?: unknown; options?: string[] }> } };
  jobs: Record<string, WorkflowJob>;
}

type Timed = Omit<Jobs[number], "steps"> & { started_at: string; completed_at: string };

interface RecordedRun {
  workflow: WorkflowName;
  title: string;
  created_at: string;
  jobs: Array<Timed & { steps: Timed[] }>;
}

const WORKFLOWS = [...new Set(RELEASE_KINDS.map((kind) => kind.workflow))];
const VERSION = "1.2.3-nightly.4";

const OWNER_LOGIN = readFileSync(new URL("../../../.github/OWNER.td", import.meta.url), "utf8")
  .split(/\r?\n/)
  .map((line) => line.trim())
  .find((line) => line && !line.startsWith("#")) ?? "";

function readWorkflow(name: string): WorkflowFile {
  return parseYaml(readFileSync(new URL(`../../../.github/workflows/${name}`, import.meta.url), "utf8")) as WorkflowFile;
}

function evaluate(expression: string, context: Values): unknown {
  const script = expression.replace(/'[^']*'|\.([A-Za-z_][\w-]*)/g, (text, key?: string) => (key ? `["${key}"]` : text));
  const scope: Values = {
    always: () => true,
    cancelled: () => false,
    contains: (haystack: unknown, needle: unknown) => (Array.isArray(haystack) ? haystack.includes(needle) : String(haystack).includes(String(needle))),
    fromJSON: (value: string) => JSON.parse(value),
    format: (template: string, ...values: unknown[]) => template.replace(/\{(\d+)\}/g, (_, index) => String(values[Number(index)])),
    github: { actor: OWNER_LOGIN, triggering_actor: OWNER_LOGIN, ref: "refs/heads/main", event_name: "workflow_dispatch" },
    ...context,
  };
  return new Function(...Object.keys(scope), `return (${script});`)(...Object.values(scope));
}

const render = (text: string, context: Values) =>
  text.replace(/\$\{\{(.*?)\}\}/gs, (_, expression: string) => String(evaluate(expression, context)));
const holds = (condition: string | undefined, context: Values) =>
  condition === undefined || Boolean(evaluate(condition.trim().replace(/^\$\{\{|\}\}$/g, ""), context));

function finishedJobs(file: WorkflowFile, kind: ReleaseKind, inputs: Values, prefix = ""): Jobs {
  const needsOf = (id: string) => [file.jobs[id]!.needs ?? []].flat();
  const outputs = (id: string) => id === "plan"
    ? Object.fromEntries(Object.entries(file.jobs[id]!.outputs ?? {}).map(([key, value]) => [key, render(value, { inputs })]))
    : { tag_sha: "verified" };
  const context = (id: string): Values => ({
    inputs,
    needs: Object.fromEntries(needsOf(id).map((need) => [need, { result: conclude(need), outputs: outputs(need) }])),
  });
  const conclude = (id: string): string => {
    const condition = file.jobs[id]!.if;
    if (!/\b(?:always|cancelled)\(/.test(condition ?? "") && needsOf(id).some((need) => conclude(need) !== "success")) return "skipped";
    return holds(condition, context(id)) ? "success" : "skipped";
  };
  const checks = kind.stages.flatMap(([, ...checks]) => checks);
  const jobs: Jobs = [];
  for (const [id, job] of Object.entries(file.jobs)) {
    const name = prefix + (job.name ?? id);
    if (!checks.some(([target]) => target === name || target.startsWith(name + " / ") || target.startsWith(name + " ("))) continue;
    const conclusion = conclude(id);
    if (job.uses && conclusion === "success") {
      const called = readWorkflow(job.uses.replace("./.github/workflows/", ""));
      jobs.push(...finishedJobs(called, kind, job.with ?? {}, name + " / "));
      continue;
    }
    const combinations = Object.values(job.strategy?.matrix ?? {}).reduce<string[][]>((rows, dimension) => {
      const options = evaluate(dimension.slice(3, -2), { inputs }) as string[];
      return rows.flatMap((row) => options.map((value) => [...row, value]));
    }, [[]]);
    const names = combinations.map((values) => values.length ? `${name} (${values.join(", ")})` : name);
    const waited = checks.filter(([target]) => target === name).map(([, step]) => step);
    const steps = (conclusion === "success" ? job.steps ?? [] : [])
      .map((step) => ({ name: render(step.name ?? "", context(id)), if: step.if }))
      .filter((step) => waited.includes(step.name))
      .map((step) => ({ name: step.name, status: "completed", conclusion: holds(step.if, context(id)) ? "success" : "skipped" }));
    for (const name of names) jobs.push({ name, status: "completed", conclusion, steps });
  }
  return jobs;
}

function runNamed(display_title: string, over: Partial<Run> = {}): Run {
  return {
    id: 1,
    event: "workflow_dispatch",
    display_title,
    status: "in_progress",
    conclusion: null,
    created_at: "2026-12-21T10:00:00Z",
    updated_at: "2026-12-21T10:00:00Z",
    ...over,
  };
}

function progress(workflow: WorkflowName, run: Run, jobs: Jobs): string {
  const matched = matchRelease(workflow, run);
  assert.ok(matched, `the tracker doesn't recognise "${run.display_title}"`);
  const [bar = "", , ...lines] = releaseSnapshot(matched, run, jobs).embed.description!.split("\n");
  return [bar.replace(/^\S+ /, ""), ...lines.filter((line) => !line.startsWith("[")).map((line) => line.split(" ")[0])].join("").replace("%", "% ");
}

function replay(file: string): string[] {
  const recorded = JSON.parse(readFileSync(new URL(`../fixtures/${file}.json`, import.meta.url), "utf8")) as RecordedRun;
  const run = runNamed(recorded.title, { created_at: recorded.created_at });
  const moments = recorded.jobs.flatMap((job) => [job, ...job.steps]).flatMap((item) => [item.started_at, item.completed_at]);
  const at = (item: Timed, moment: string) => {
    if (item.completed_at <= moment) return { name: item.name, status: item.status, conclusion: item.conclusion };
    return { name: item.name, status: item.started_at <= moment ? "in_progress" : "queued", conclusion: null };
  };
  const seen = [...new Set(moments)].sort().map((moment) =>
    progress(recorded.workflow, run, recorded.jobs.map((job) => ({ ...at(job, moment), steps: job.steps.map((step) => at(step, moment)) }))));
  return seen.filter((line, index) => line !== seen[index - 1]);
}

test("every way to start a tracked release finishes every stage, on jobs and steps its workflow really runs", () => {
  const covered = new Set<ReleaseKind>();
  for (const workflow of WORKFLOWS) {
    const file = readWorkflow(workflow);
    const declared = file.on.workflow_dispatch.inputs;
    const defaults = Object.fromEntries(Object.entries(declared).map(([name, input]) => [name, input.default ?? ""]));
    const check = (overrides: Values, tracked: boolean) => {
      const inputs = { ...defaults, ...overrides };
      const run = runNamed(render(file["run-name"], { inputs }));
      const matched = matchRelease(workflow, run);
      assert.equal(Boolean(matched), tracked, run.display_title);
      if (!matched) return;
      covered.add(matched.kind);
      assert.equal(matched.version, run.display_title.includes(VERSION) ? VERSION : undefined, run.display_title);
      const jobs = finishedJobs(file, matched.kind, inputs);
      for (const stage of resolveStages(matched.kind, run, jobs)) {
        assert.equal(stage.state, "done", `"${run.display_title}" never finishes "${stage.label}"`);
      }
      for (const shard of jobs.filter((job) => job.name.startsWith("windows / test ("))) {
        const pending = jobs.filter((job) => job !== shard);
        const verification = resolveStages(matched.kind, run, pending).find((stage) => stage.label === "Verification");
        assert.equal(verification?.state, "active", `Verification must wait for ${shard.name}`);
      }
    };
    if (workflow === "release.yml") {
      for (const version of [VERSION, ""]) {
        for (const from_run of ["", "123"]) {
          for (const skip_perf of [true, false]) check({ version, from_run, skip_perf, dry_run: false }, true);
        }
        check({ version, dry_run: true }, false);
        check({ version, windows_signpath: true, dry_run: false }, false);
      }
    } else {
      for (const channel of declared.channel!.options!) {
        for (const platforms of declared.platforms!.options!) {
          for (const ios_build of ["", "12"]) {
            check({ channel, platforms, ios_build, dry_run: false }, true);
            check({ channel, platforms, ios_build, dry_run: true }, false);
          }
        }
        for (const ios_action of declared.ios_action!.options!) {
          check({ channel, platforms: "ios", ios_action, dry_run: false }, ["release", "upload", "app-store", "public-link"].includes(ios_action));
        }
      }
    }
  }
  assert.deepEqual(RELEASE_KINDS.filter((kind) => !covered.has(kind)).map((kind) => kind.marker), [], "no run-name gives these markers");
});

test("release run names carry nothing private", () => {
  const forbidden = /github\.(?:sha|ref|actor)|secrets\.|inputs\.(?:gpui_ref|commit|udid|email|signing_request|notes|ios_notes)/;
  for (const workflow of WORKFLOWS) assert.doesNotMatch(readWorkflow(workflow)["run-name"], forbidden, workflow);
});

test("release fixtures move through every stage", () => {
  assert.deepEqual(replay("desktop-promoted"), ["0% 🔄◻️◻️◻️◻️", "80% ✅✅✅✅◻️", "80% ✅✅✅✅🔄", "100% ✅"]);
  assert.deepEqual(replay("desktop-full"), [
    "0% 🔄◻️◻️◻️◻️", "20% ✅◻️◻️◻️◻️", "20% ✅🔄◻️◻️◻️", "40% ✅✅◻️◻️◻️", "40% ✅✅🔄◻️◻️",
    "60% ✅✅✅◻️◻️", "60% ✅✅✅🔄◻️", "80% ✅✅✅✅◻️", "80% ✅✅✅✅🔄", "100% ✅",
  ]);
  assert.deepEqual(replay("iphone-testflight"), ["0% ◻️◻️◻️", "0% 🔄◻️◻️", "33% ✅🔄◻️", "66% ✅✅◻️", "66% ✅✅🔄", "99% ✅✅✅"]);
  assert.deepEqual(replay("iphone-beta-review"), ["0% ◻️", "0% 🔄", "99% ✅"]);
  assert.deepEqual(replay("android-draft"), ["0% 🔄◻️◻️◻️◻️", "20% ✅🔄◻️◻️◻️", "40% ✅✅🔄◻️◻️", "60% ✅✅✅🔄◻️", "80% ✅✅✅✅🔄", "99% ✅✅✅✅✅"]);
});

test("jobs skipped by a failure don't count as done, and jobs a promoted release never needs do", () => {
  const job = (name: string, conclusion: string) => ({ name, status: "completed", conclusion });
  const skipped = ["macos", "linux", "windows", "perf-gate"].map((name) => job(name, "skipped"));
  const failed = runNamed("Release 0.2.53", { status: "completed", conclusion: "failure" });
  const checks = job("generalized-tests", "success");
  assert.match(progress("release.yml", failed, [checks, job("macos / build (arm64)", "failure"), job("publish", "skipped")]), /^20%/);
  assert.match(progress("release.yml", failed, [job("generalized-tests", "failure"), ...skipped, job("publish", "skipped")]), /^0%/);
  assert.match(progress("release.yml", failed, [checks, ...skipped, job("publish", "failure")]), /^80%/);
});
