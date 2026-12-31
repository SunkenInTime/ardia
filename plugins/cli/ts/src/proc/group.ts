import { type ChildProcess, spawn, spawnSync } from "node:child_process";
import { join } from "node:path";
import os from "node:os";
import { registerGroup, strerror, unregisterGroup } from "../libc.ts";
import { isCompiledPath } from "../install.ts";
import { JOB_ARGUMENT } from "../flush-argument.ts";
import { systemProgram, WindowsJob } from "../windows.ts";
import type { StartReport } from "./job-command.ts";

const WINDOWS = process.platform === "win32";

export type Ran = { code: number; stdout: Buffer; stderr: Buffer };
export type Stdio = "pipe" | "ignore" | "inherit";
export type SpawnOptions = { env?: Record<string, string | undefined>; cwd?: string; stdin?: Stdio; stdout?: Stdio; stderr?: Stdio; startWithin?: number; signal?: AbortSignal };
export type RunOptions = { input?: Uint8Array; timeout: number; env?: Record<string, string | undefined>; cwd?: string; limit?: number; grace?: number; signal?: AbortSignal };

export const KILL_GRACE = 0.5;
const START_TIMEOUT = 15;

export class SpawnFailed extends Error {
  constructor(
    readonly code: string,
    readonly errno: number,
  ) {
    super(code);
  }

  get strerror(): string {
    try {
      return strerror(this.errno);
    } catch {
      return this.code;
    }
  }
}

export const UNTRACKED_HELPER = "too many helper processes are running for ardia to track another, so it stopped it";

export class HelperUntracked extends SpawnFailed {
  constructor() {
    super("EAGAIN", (os.constants.errno as Record<string, number | undefined>)["EAGAIN"] ?? 35);
    this.message = UNTRACKED_HELPER;
  }

  override get strerror(): string {
    return UNTRACKED_HELPER;
  }
}

export const groupStats = { untracked: 0 };

export class RunTimedOut extends Error {}
export class RunCancelled extends Error {}

function failedWith(name: string): SpawnFailed {
  return new SpawnFailed(name, (os.constants.errno as Record<string, number | undefined>)[name] ?? 5);
}

function describe(error: unknown): SpawnFailed {
  const code = (error as { code?: unknown }).code;
  return failedWith(typeof code === "string" ? code : "EIO");
}

export type Reporter = Pick<ChildProcess, "on" | "off">;

export function commandStarted(child: Reporter, within: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    const settle = (finish: () => void) => {
      clearTimeout(timer);
      signal?.removeEventListener("abort", cancel);
      child.off("message", heard);
      child.off("exit", ended);
      finish();
    };
    const heard = (message: unknown) => {
      const report = message as StartReport;
      settle(() => ("failed" in report ? reject(failedWith(report.failed)) : resolve()));
    };
    const ended = () => settle(() => reject(new HelperUntracked()));
    const cancel = () => settle(() => reject(new RunCancelled()));
    const timer = setTimeout(() => settle(() => reject(new RunTimedOut())), Math.max(0, within * 1000));
    child.on("message", heard);
    child.on("exit", ended);
    signal?.addEventListener("abort", cancel, { once: true });
    if (signal?.aborted) cancel();
  });
}

const JOBS = new Map<number, WindowsJob>();
const FINISHED = new Set<WindowsJob>();

export function signalGroup(pid: number, signal: NodeJS.Signals | 0): boolean {
  const job = JOBS.get(pid);
  if (job !== undefined) return signal === 0 ? job.alive() : job.terminate();
  try {
    if (WINDOWS && signal !== 0) {
      return spawnSync(systemProgram("taskkill.exe"), ["/PID", String(pid), "/T", "/F"], { stdio: "ignore", windowsHide: true, timeout: 2000 }).status === 0;
    }
    process.kill(WINDOWS ? pid : -pid, signal);
    return true;
  } catch {
    return false;
  }
}

export function signalLeader(pid: number, signal: NodeJS.Signals): boolean {
  try {
    process.kill(pid, signal);
    return true;
  } catch {
    return false;
  }
}

export function exitStatus(child: ChildProcess): number {
  if (child.exitCode !== null) return child.exitCode;
  const signalled = child.signalCode === null ? undefined : (os.constants.signals as Record<string, number | undefined>)[child.signalCode];
  return -(signalled ?? 1);
}

const GROUPS = new Map<number, GroupChild>();

export function liveGroups(): number[] {
  return [...GROUPS.keys()];
}

export function killLiveGroups(): void {
  for (const [pid, group] of GROUPS) {
    group.signal("SIGKILL");
    untrack(pid);
  }
  GROUPS.clear();
}

process.on("exit", killLiveGroups);

function untrack(pid: number): void {
  JOBS.get(pid)?.close();
  JOBS.delete(pid);
  unregisterGroup(pid);
}

function tracked(pid: number): boolean {
  try {
    return registerGroup(pid) === 0;
  } catch {
    return false;
  }
}

function sleepMs(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

const STOP_POLL_MS = 20;

export class GroupChild {
  readonly closed: Promise<number>;
  private reaped = false;
  private live = true;
  private stopping: Promise<void> | undefined;

  constructor(
    readonly child: ChildProcess,
    readonly pid: number,
  ) {
    GROUPS.set(pid, this);
    child.on("exit", () => {
      this.reaped = true;
    });
    this.closed = new Promise((resolve) => child.on("close", () => resolve(exitStatus(child))));
  }

  get exited(): boolean {
    return this.reaped;
  }

  get terminating(): boolean {
    return this.stopping !== undefined;
  }

  signal(signal: NodeJS.Signals): void {
    if (!this.live || (WINDOWS && this.reaped && !JOBS.has(this.pid))) return;
    if (!signalGroup(this.pid, signal) && !this.reaped) signalLeader(this.pid, signal);
  }

  groupAlive(): boolean {
    return this.live && !(WINDOWS && this.reaped && !JOBS.has(this.pid)) && signalGroup(this.pid, 0);
  }

  forget(): void {
    if (this.stopping !== undefined) return;
    const job = this.live ? JOBS.get(this.pid) : undefined;
    if (job) {
      JOBS.delete(this.pid);
      FINISHED.add(job);
    }
    this.unregister();
    for (const finished of FINISHED) {
      if (finished.alive() && !finished.outlive()) continue;
      finished.close();
      FINISHED.delete(finished);
    }
  }

  private unregister(): void {
    if (!this.live) return;
    this.live = false;
    GROUPS.delete(this.pid);
    untrack(this.pid);
  }

  release(): void {
    this.child.stdin?.destroy();
    this.child.stdout?.destroy();
    this.child.stderr?.destroy();
  }

  terminate(grace: number = KILL_GRACE, drain = 0): Promise<void> {
    this.stopping ??= this.stop(grace, drain);
    return this.stopping;
  }

  private async stop(grace: number, drain: number): Promise<void> {
    try {
      if (this.live) {
        this.signal("SIGTERM");
        const ends = performance.now() + grace * 1000;
        for (let left = ends - performance.now(); left > 0 && this.groupAlive(); left = ends - performance.now()) await sleepMs(Math.min(STOP_POLL_MS, left));
        if (this.groupAlive()) this.signal("SIGKILL");
        this.unregister();
      }
      if (drain > 0) await Promise.race([this.closed, sleepMs(drain * 1000)]);
    } finally {
      this.release();
    }
  }

  untracked(): void {
    groupStats.untracked += 1;
    this.stopping = Promise.resolve();
    try {
      this.signal("SIGKILL");
    } finally {
      this.live = false;
      GROUPS.delete(this.pid);
      this.release();
    }
  }
}

export function spawnGroup(argv: readonly string[], options: SpawnOptions, listen: (group: GroupChild) => void): Promise<GroupChild> {
  return new Promise((resolve, reject) => {
    if (options.signal?.aborted) return reject(new RunCancelled());
    let child: ChildProcess;
    const job = WINDOWS ? WindowsJob.create() : undefined;
    if (WINDOWS && !job) return reject(new HelperUntracked());
    try {
      const entry = isCompiledPath(import.meta.path) ? [] : [join(import.meta.dir, "..", "windows-main.ts")];
      const command = job ? [process.execPath, ...entry, JOB_ARGUMENT, job.name, ...argv] : argv;
      child = spawn(command[0] as string, command.slice(1), {
        windowsHide: true,
        stdio: [options.stdin ?? "ignore", options.stdout ?? "ignore", options.stderr ?? "ignore", ...(job ? ["ipc" as const] : [])],
        env: options.env ?? process.env,
        shell: false,
        detached: true,
        ...(options.cwd === undefined ? {} : { cwd: options.cwd }),
      });
    } catch (error) {
      job?.close();
      reject(describe(error));
      return;
    }
    if (child.pid === undefined) {
      job?.close();
      child.once("error", (error) => reject(describe(error)));
      return;
    }
    child.on("error", () => {});
    if (job) {
      if (!job.assign(child.pid)) {
        child.kill("SIGKILL");
        job.close();
        reject(new HelperUntracked());
        return;
      }
      JOBS.set(child.pid, job);
    }
    const group = new GroupChild(child, child.pid);
    if (!tracked(child.pid)) {
      group.untracked();
      reject(new HelperUntracked());
      return;
    }
    if (!job) {
      listen(group);
      resolve(group);
      return;
    }
    commandStarted(child, options.startWithin ?? START_TIMEOUT, options.signal).then(
      () => {
        listen(group);
        child.disconnect();
        resolve(group);
      },
      (error: unknown) => {
        void group.terminate(0).finally(() => reject(error));
      },
    );
  });
}

function sink(limit: number): { push: (chunk: Buffer) => void; take: () => Buffer } {
  const chunks: Buffer[] = [];
  let size = 0;
  return {
    push(chunk: Buffer) {
      if (size < limit) chunks.push(chunk.subarray(0, Math.max(0, limit - size)));
      size += chunk.length;
    },
    take: () => Buffer.concat(chunks),
  };
}

export function run(argv: readonly string[], options: RunOptions): Promise<Ran> {
  const signal = options.signal;
  if (signal?.aborted) return Promise.reject(new RunCancelled());
  const limit = options.limit ?? 64 * 1024 * 1024;
  const grace = (options.grace ?? KILL_GRACE) * 1000;
  const ends = performance.now() + options.timeout * 1000;
  const spawning: SpawnOptions = {
    stdin: options.input === undefined ? "ignore" : "pipe",
    stdout: "pipe",
    stderr: "pipe",
    startWithin: options.timeout,
    ...(signal === undefined ? {} : { signal }),
    ...(options.env === undefined ? {} : { env: options.env }),
    ...(options.cwd === undefined ? {} : { cwd: options.cwd }),
  };
  let ran: Promise<Ran>;
  return spawnGroup(argv, spawning, (group) => {
    ran = collect(group, options, limit, grace, signal, ends);
  }).then(() => ran);
}

function collect(group: GroupChild, options: RunOptions, limit: number, grace: number, signal: AbortSignal | undefined, ends: number): Promise<Ran> {
  return new Promise<Ran>((resolve, reject) => {
    const child = group.child;
    const out = sink(limit);
    const err = sink(limit);
    let settled = false;
    const settle = (finish: () => void) => {
      if (settled) return;
      settled = true;
      clearTimeout(deadline);
      signal?.removeEventListener("abort", cancel);
      finish();
    };
    const stop = (why: "timeout" | "cancelled") => {
      if (settled || group.terminating) return;
      settle(() => reject(why === "cancelled" ? new RunCancelled() : new RunTimedOut()));
      group.terminate(grace / 1000).catch(() => {});
    };
    const deadline = setTimeout(() => stop("timeout"), Math.max(0, ends - performance.now()));
    const cancel = () => stop("cancelled");
    signal?.addEventListener("abort", cancel, { once: true });
    if (signal?.aborted) cancel();
    void group.closed.then((code) => {
      group.forget();
      settle(() => resolve({ code, stdout: out.take(), stderr: err.take() }));
    });
    child.stdout?.on("data", (chunk: Buffer) => out.push(chunk));
    child.stderr?.on("data", (chunk: Buffer) => err.push(chunk));
    if (options.input !== undefined && child.stdin) {
      child.stdin.on("error", () => {});
      child.stdin.end(Buffer.from(options.input));
    }
  });
}
