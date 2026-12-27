import { existsSync, realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { earlierRuns as earlierRunsOf, jobFingerprints, lookUp, notice, orRunEverything, queryFor, reusableJobs, saveOutputs } from "./check-reuse.mjs";
export { MAX_AGE_MS } from "./check-reuse.mjs";

const SOURCE = { workflow: "Rust", workflowPath: ".github/workflows/rust.yml", scopeJob: "Rust check scope", title: "Rust job scopes" };

export const JOBS = {
  core_linux: { id: "core-linux", check: "core-rs (ubuntu-latest)", reads: ["core_linux"] },
  core_exports: { id: "core-linux-exports", check: "core-rs exports (workspace)", reads: ["core_linux"] },
  core_boringssl: { id: "core-linux-boringssl", check: "core-rs BoringSSL (ubuntu-latest)", reads: ["core_linux", "crypto_or_boringssl"] },
  core_macos: { id: "core-macos", check: "core-rs (macos-latest)", reads: ["apple_ffi", "core_macos"] },
  core_windows: { id: "core-windows", check: "core-rs (windows-latest)", reads: ["core_windows"] },
  update_helper: { id: "linux-update-helper", check: "Linux update helper and ardia-update-verify in Debian, Ubuntu and Arch", reads: ["update_helper"] },
};

export const QUERY = queryFor(SOURCE.scopeJob);
export const earlierRuns = (options) => earlierRunsOf({ ...SOURCE, ...options });
export const fingerprints = (scope) => jobFingerprints(JOBS, scope, (value) => value === "true" || value === "false");
export const record = (scope) => notice(SOURCE.title, Object.entries(fingerprints(scope)));

export function reuse({ runs, scope }) {
  const reusable = reusableJobs({ jobs: JOBS, runs, wanted: fingerprints(scope), checksOf: ({ check }) => [check], covers: ({ check }, name) => name === check });
  return Object.fromEntries(reusable.map((job) => [`reuse_${job}`, "true"]));
}

function main(env, mode) {
  const scope = JSON.parse(env.SCOPE);
  if (mode === "--record") return console.log(record(scope));
  saveOutputs(env, reuse({ runs: lookUp(env, SOURCE), scope }));
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) {
  orRunEverything(SOURCE.title, () => main(process.env, process.argv[2]));
}
