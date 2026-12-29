import { spawnSync } from "node:child_process";

export function killPidIfCommandMatches(pid: unknown, command: RegExp): boolean {
  if (typeof pid !== "number" || !Number.isInteger(pid) || pid <= 1 || pid === process.pid) return false;
  const ps = spawnSync("ps", ["-o", "command=", "-p", String(pid)], { encoding: "utf8", timeout: 5_000 });
  if (ps.status !== 0 || !command.test(ps.stdout.trim())) return false;
  try {
    process.kill(pid, "SIGKILL");
    return true;
  } catch {
    return false;
  }
}
