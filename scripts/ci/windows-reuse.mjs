import { existsSync, realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { earlierRuns as earlierRunsOf, jobFingerprints, lookUp, newest, notice, orRunEverything, passed, queryFor, saveOutputs } from "./check-reuse.mjs";
export { MAX_AGE_MS } from "./check-reuse.mjs";

const SOURCE = { workflow: "Windows", scopeJob: "identity", title: "Windows job scopes" };

const X64 = ["full", "package_build", "version"];
const ARM64 = ["arm64_build", "full", "version"];
const PARTS = ["2", "3", "4", "5", "7"];
export const JOBS = {
  x64_build: { check: "Windows GPUI (x64 build)", reads: X64 },
  x64: { check: "Windows GPUI (x64)", reads: X64, build: "x64_build", fullOnly: true },
  x64_smoke: { check: "Windows GPUI smoke (x64)", reads: X64, build: "x64_build", fullOnly: true },
  x64_update: { check: "Windows GPUI update (x64)", parts: PARTS, reads: X64, build: "x64_build", fullOnly: true },
  arm64_build: { check: "Windows GPUI (arm64 build)", reads: ARM64 },
  arm64: { check: "Windows GPUI (arm64)", reads: ARM64, build: "arm64_build" },
  arm64_update: { check: "Windows GPUI update (arm64)", parts: PARTS, reads: ARM64, build: "arm64_build", fullOnly: true },
};

export const QUERY = queryFor(SOURCE.scopeJob);
export const earlierRuns = (options) => earlierRunsOf({ ...SOURCE, ...options });
export const fingerprints = (scope) => jobFingerprints(JOBS, scope, Boolean);
export const record = (scope) => notice(SOURCE.title, Object.entries(fingerprints(scope)));

const withoutPart = (name) => name.replace(/, part [^)]*\)$/, ")");
export const checksOf = ({ check, parts }) => parts?.map((part) => check.replace(/\)$/, `, part ${part})`)) ?? [check];

export function reuse({ runs, scope }) {
  const wanted = fingerprints(scope);
  const green = {};
  for (const [job, { check }] of Object.entries(JOBS)) {
    const run = newest(runs, (name) => withoutPart(name) === check);
    if (run && passed(run, checksOf(JOBS[job])) && wanted[job] && run.scopes[job] === wanted[job]) green[job] = run;
  }
  const tested = (job) => Boolean(green[job] && green[JOBS[job].build] && passed(green[job], checksOf(JOBS[JOBS[job].build])));
  const testsOf = (build) => Object.keys(JOBS).filter((job) => JOBS[job].build === build && (!JOBS[job].fullOnly || scope.full === "true"));
  const reusable = Object.keys(JOBS).filter((job) => (JOBS[job].build ? tested(job) : green[job] && testsOf(job).every(tested)));
  return Object.fromEntries(reusable.map((job) => [`reuse_${job}`, "true"]));
}

function main(env, mode) {
  const scope = { ...JSON.parse(env.SCOPE), version: env.VERSION };
  if (mode === "--record") return console.log(record(scope));
  saveOutputs(env, reuse({ runs: lookUp(env, SOURCE), scope }));
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) {
  orRunEverything(SOURCE.title, () => main(process.env, process.argv[2]));
}
