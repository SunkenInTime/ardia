import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { hostname } from "node:os";
import { join } from "node:path";

const thisHost = hostname().split(".")[0];

export function refusedHere(what, { env = process.env, platform = process.platform, host = thisHost } = {}) {
  if (platform !== "darwin" || env.GITHUB_ACTIONS === "true" || (env.ARDIA_THROWAWAY_HOST && env.ARDIA_THROWAWAY_HOST === host)) return false;
  return `${what}: only in GitHub Actions or on the throwaway Mac that ARDIA_THROWAWAY_HOST names (this is ${host})`;
}

function realPath(tool) {
  if (tool === "python3") return spawnSync("python3", ["-I", "-c", "import sys; print(sys.executable)"], { encoding: "utf8" }).stdout.trim();
  return process.env.PATH.split(":").filter((folder) => folder.startsWith("/")).map((folder) => join(folder, tool)).find((file) => existsSync(file));
}

export function closedPath(bin, harmless) {
  mkdirSync(bin, { recursive: true });
  for (const tool of harmless) {
    const real = realPath(tool);
    if (!real) throw new Error(`no ${tool} on this computer`);
    if (!existsSync(join(bin, tool))) writeFileSync(join(bin, tool), `#!/bin/sh\nexec "${real}" "$@"\n`, { mode: 0o755 });
  }
  return bin;
}
