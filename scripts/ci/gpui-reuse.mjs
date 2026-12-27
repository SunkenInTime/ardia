import { existsSync, realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { earlierRuns as earlierRunsOf, jobFingerprints, lookUp, newest, notice, orRunEverything, passed, queryFor, saveOutputs } from "./check-reuse.mjs";
export { MAX_AGE_MS, queryFor } from "./check-reuse.mjs";

const SOURCE = { workflow: "GPUI", workflowPath: ".github/workflows/gpui.yml", scopeJob: "GPUI test scope", title: "GPUI job scopes" };
const VERDICT = "GPUI crates";

const LINT_READS = ["full", "main_lint_crates_csv"];
export const JOBS = {
  planner_tests: { checks: ["GPUI planner tests"], reads: ["planner_tests_full", "run_planner_tests"] },
  lint: { checks: ["GPUI lint (Linux)"], reads: [...LINT_READS, "crates_csv", "run_lint", "run_linux_clippy", "warm_linux_lint_crates_csv"] },
  linux: {
    checks: ["GPUI Linux (x64) build", "GPUI Linux shards"],
    reads: ["full", "linux_crates_csv", "linux_shards", "linux_unify_crates_csv", "linux_visual", "run_linux_os", "run_linux_portable"],
  },
  engine_smoke: { checks: ["GPUI engine smoke (Linux)", "GPUI engine smoke (Windows)"], reads: ["run_engine_smoke"] },
  macos: {
    checks: ["GPUI macOS (native)"],
    reads: ["full", "macos_all_tests", "macos_attached", "macos_crates_csv", "macos_unify_crates_csv", "macos_visual", "run_linux_portable", "run_macos"],
  },
  macos_lint: { checks: ["GPUI lint (macOS)"], reads: ["full", "macos_lint_crates_csv", "main_macos_lint_crates_csv", "run_macos_lint", "warm_macos_lint_crates_csv"] },
  bundle: { checks: ["GPUI macOS bundle"], reads: ["run_macos_bundle"] },
  windows_lint: { checks: ["GPUI lint (Windows)"], reads: [...LINT_READS, "run_windows_lint", "warm_windows_lint_crates_csv", "windows_lint_crates_csv"] },
  windows: {
    checks: ["GPUI Windows (x64)"],
    reads: ["full", "run_windows_tests", "windows_portable_crates_csv", "windows_refresh", "windows_test_crates_csv", "windows_tests", "windows_unify_crates_csv"],
  },
};

export const QUERY = queryFor(SOURCE.scopeJob);
export const earlierRuns = (options) => earlierRunsOf({ ...SOURCE, ...options });
export const fingerprints = (scope) => jobFingerprints(JOBS, scope, (value) => value !== undefined);
export const record = (scope) => notice(SOURCE.title, Object.entries(fingerprints(scope)));

export function reuse({ runs, scope }) {
  const found = {};
  const wanted = fingerprints(scope);
  for (const [job, { checks }] of Object.entries(JOBS)) {
    const run = newest(runs, (name) => checks.includes(name));
    if (run && passed(run, checks) && wanted[job] && run.scopes[job] === wanted[job]) found[job] = run;
  }
  const outputs = Object.fromEntries(Object.keys(found).map((job) => [`reuse_${job}`, "true"]));
  if (scope.run_macos !== "true") return outputs;
  const { macos, linux } = found;
  const needsLinux = scope.run_linux_portable === "true";
  if (macos && (!needsLinux || linux === macos) && passed(macos, [VERDICT])) return { ...outputs, reports_verified: "true" };
  if (macos) outputs.macos_reports_run = String(macos.id);
  if (needsLinux && linux) outputs.linux_reports_run = String(linux.id);
  return outputs;
}

function main(env, mode) {
  const scope = JSON.parse(env.SCOPE);
  if (mode === "--record") return console.log(record(scope));
  saveOutputs(env, reuse({ runs: lookUp(env, SOURCE), scope }));
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) {
  orRunEverything(SOURCE.title, () => main(process.env, process.argv[2]));
}
