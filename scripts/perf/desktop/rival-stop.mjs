import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { constants } from "node:os";
import { fileURLToPath } from "node:url";
import { isAlive } from "../../lib/pid.mjs";
import { boundedProcessTable } from "./processes.mjs";

const PS_TIMEOUT_MS = 3000;
const LOCKED = fileURLToPath(new URL("../../dev/agent/locked", import.meta.url));
const ENDS_WITH_BENCH = 'my ($bench, $end) = (shift, time + 30); my $pid = fork // exit 1; $pid or exec @ARGV or exit 127; until (waitpid $pid, 1) { kill "KILL", -$$ if getppid != $bench || time > $end; select undef, undef, undef, 0.1 } exit($? & 127 ? 128 + ($? & 127) : $? >> 8)';
const tiedToBench = (args) => ["-e", ENDS_WITH_BENCH, String(process.pid), LOCKED, ...args];

export function runLocked(args) {
  const run = spawnSync("perl", tiedToBench(args), { encoding: "utf8", detached: true, timeout: 10_000, killSignal: "SIGKILL" });
  if (run.error?.code === "ETIMEDOUT") try {
    process.kill(-run.pid, "SIGKILL");
  } catch {}
  return run;
}

export const clearLeftoverHold = () => spawn("perl", tiedToBench(["perflab", "--wait", "20", "--", "true"]), { detached: true, stdio: "ignore" }).unref();

export async function openApp(args) {
  const child = spawn("open", args, { detached: true, stdio: ["ignore", "ignore", "pipe"] });
  let said = "";
  child.stderr?.on("data", (data) => (said += data));
  const [status, signal] = await once(child, "close");
  if (status !== 0) throw new Error(`open ${args.join(" ")} failed (${signal ?? `exit ${status}`}): ${said.trim()}`);
}

export function stopApps(apps, { termMs = 15_000, killMs = 5_000, pollMs = 200, appearMs = 10_000, table = () => boundedProcessTable(PS_TIMEOUT_MS) } = {}) {
  const known = new Map();
  const appeared = new Set();
  const pids = () => {
    const rows = table();
    const startedAt = new Map(rows.map((row) => [row.pid, row.started]));
    return [...apps].flatMap((app) => {
      let listed;
      if (rows.length) try {
        listed = app.ownPids(rows).map((p) => p.pid);
      } catch {}
      const seen = known.get(app) ?? new Map(listed ? [] : [[app.pid, startedAt.get(app.pid)]]);
      known.set(app, seen);
      if (listed?.length) appeared.add(app);
      for (const pid of listed ?? []) seen.set(pid, startedAt.get(pid));
      for (const [pid, started] of seen) if (!isAlive(pid) || (rows.length && startedAt.get(pid) !== started)) seen.delete(pid);
      return [...seen.keys()];
    });
  };
  const sleeper = new Int32Array(new SharedArrayBuffer(4));
  const cancelled = performance.now();
  const launching = () => performance.now() - cancelled < appearMs && [...apps].some((app) => app.launching && !appeared.has(app));
  let remaining = pids();
  for (const [signal, ms] of [["SIGTERM", termMs], ["SIGKILL", killMs]]) {
    const signalled = new Set();
    const deadline = performance.now() + ms;
    for (;;) {
      for (const pid of remaining) if (!signalled.has(pid)) {
        signalled.add(pid);
        try {
          process.kill(pid, signal);
        } catch {}
      }
      if ((!remaining.length && !launching()) || performance.now() >= deadline) break;
      Atomics.wait(sleeper, 0, 0, Math.max(0, Math.min(pollMs, deadline - performance.now())));
      remaining = pids();
    }
  }
  return remaining;
}

export function onCancel(stop) {
  for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"])
    process.on(signal, () => {
      try {
        stop(signal);
      } finally {
        process.exit(128 + constants.signals[signal]);
      }
    });
}
