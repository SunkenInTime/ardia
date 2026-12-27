import { existsSync, realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { earlierRuns as earlierRunsOf, jobFingerprints, lookUp, notice, orRunEverything, queryFor, reusableJobs, saveOutputs } from "./check-reuse.mjs";
export { MAX_AGE_MS } from "./check-reuse.mjs";

const SOURCE = { workflow: "Linux", workflowPath: ".github/workflows/linux.yml", scopeJob: "identity", title: "Linux job scopes" };

const X64 = ["full", "main_thread_waits", "package_build", "version"];
const ARM64 = ["arm64_build", "full", "package_build", "version"];
const onBothDisplays = (name) => ({ checks: [name, `${name}-wayland`], unsplit: `${name}\${{ matrix.suffix }}` });
export const JOBS = {
  scripts: { id: "gpui-scripts", checks: ["Linux GPUI scripts"], reads: ["package_build"] },
  x64_build: { id: "gpui-x64", checks: ["Linux GPUI (x64)"], reads: X64 },
  x64_verify: { id: "gpui-verify", ...onBothDisplays("Linux GPUI verify (x64)"), reads: X64, build: "x64_build" },
  x64_reauth: { id: "gpui-reauth", ...onBothDisplays("Linux GPUI login password check (x64)"), reads: X64, build: "x64_build" },
  arm64_build: { id: "gpui-arm64", checks: ["Linux GPUI (arm64)"], reads: [...ARM64, "main_thread_waits"] },
  arm64_verify: { id: "gpui-verify-arm64", ...onBothDisplays("Linux GPUI verify (arm64)"), reads: ARM64, build: "arm64_build" },
};
export const INSTALL = { id: "gpui-install", unsplit: "Linux GPUI install (x64 ${{ matrix.suite }})", reads: ["full", "package_build", "version"], build: "x64_build" };

const installJob = (suite) => `x64_install_${suite}`;
const suitesIn = (scope) => (scope.full === "true" ? JSON.parse(scope.install_suites) : []);

export function jobsIn(scope) {
  const { x64_reauth, ...jobs } = JOBS;
  const installs = suitesIn(scope).map((suite) => [installJob(suite), { ...INSTALL, checks: [INSTALL.unsplit.replace("${{ matrix.suite }}", suite)] }]);
  return { ...jobs, ...(scope.main_thread_waits === "true" && { x64_reauth }), ...Object.fromEntries(installs) };
}

export const QUERY = queryFor(SOURCE.scopeJob);
export const earlierRuns = (options) => earlierRunsOf({ ...SOURCE, ...options });
export const fingerprints = (scope) => jobFingerprints(jobsIn(scope), scope, Boolean);
export const record = (scope) => notice(SOURCE.title, Object.entries(fingerprints(scope)));

export function reuse({ runs, scope }) {
  const reusable = reusableJobs({
    jobs: jobsIn(scope), runs, wanted: fingerprints(scope),
    checksOf: ({ checks }) => checks,
    covers: ({ checks, unsplit }, name) => checks.includes(name) || name === unsplit,
  });
  const outputs = Object.fromEntries(reusable.filter((job) => job in JOBS).map((job) => [`reuse_${job}`, "true"]));
  const suites = suitesIn(scope);
  const left = suites.filter((suite) => !reusable.includes(installJob(suite)));
  if (left.length === suites.length) return outputs;
  return left.length ? { ...outputs, install_suites: JSON.stringify(left) } : { ...outputs, reuse_x64_install: "true" };
}

function main(env, mode) {
  const scope = { ...JSON.parse(env.SCOPE), version: env.VERSION };
  if (mode === "--record") return console.log(record(scope));
  saveOutputs(env, reuse({ runs: lookUp(env, SOURCE), scope }));
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) {
  orRunEverything(SOURCE.title, () => main(process.env, process.argv[2]));
}
