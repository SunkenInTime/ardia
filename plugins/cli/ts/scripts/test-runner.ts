import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const TEST_FILE_RE = /\.(test|spec)\.(ts|tsx|js|jsx|mts|cts|mjs|cjs)$/;
const DEFAULT_FILE_TIMEOUT_MS = 300_000;
const DEFAULT_POST_SUMMARY_GRACE_MS = 10_000;
const MAX_TIMER_MS = 2_147_483_647;
const KILL_ESCALATION_MS = 2_000;
const POST_EXIT_DRAIN_MS = 500;
const DIAGNOSE_TIMEOUT_MS = 1_500;
const MAX_DIAGNOSTIC_ITEMS = 32;
const MAX_CAPTURE_BYTES = 16 * 1024 * 1024;
const SUMMARY_TAIL_CHARS = 512;
const SUMMARY_LINE_RE = /^Ran \d+ tests? across \d+ files?\. \[[^\]]+\]\r?$/m;
const LSOF_BIN = ["/usr/sbin/lsof", "/usr/bin/lsof"].find((candidate) => fs.existsSync(candidate));
const BUN_TEST_VALUE_FLAGS = new Set([
  "-t",
  "--test-name-pattern",
  "--timeout",
  "--rerun-each",
  "--retry",
  "--max-concurrency",
  "--seed",
  "--coverage-reporter",
  "--coverage-dir",
  "--reporter",
  "--reporter-outfile",
  "-r",
  "--preload",
  "-d",
  "--define",
  "--conditions",
  "--env-file",
  "--tsconfig-override",
  "-c",
  "--config",
]);
const REJECTED_BUN_FLAGS = new Set(["--parallel", "--isolate"]);

export type RunnerOptions = {
  roots: string[];
  explicitPaths: string[];
  excludes: string[];
  jobs: number;
  fileTimeoutMs: number;
  postSummaryGraceMs: number;
  passWithNoTests: boolean;
  bunArgs: string[];
  cwd: string;
};

export type FileResult = {
  file: string;
  code: number | null;
  signal: NodeJS.Signals | null;
  timedOut: boolean;
  hungAfterReport: boolean;
  spawnError: string | null;
  drainedAfterExit: boolean;
  diagnostics: string | null;
  elapsedMs: number;
  pid: number | undefined;
  output: string;
};

export type SuiteResult = {
  results: FileResult[];
  elapsedMs: number;
  abortedSignal: NodeJS.Signals | null;
};

function parsePositiveInt(raw: string | undefined, label: string, max?: number): number | undefined {
  if (raw === undefined || raw === "") return undefined;
  if (!/^\d+$/.test(raw)) throw new Error(`invalid ${label}: ${raw}`);
  const value = Number(raw);
  if (!Number.isSafeInteger(value) || value < 1) throw new Error(`invalid ${label}: ${raw}`);
  if (max !== undefined && value > max) throw new Error(`invalid ${label}: ${raw} exceeds maximum ${max}`);
  return value;
}

function requirePositiveInt(raw: string, label: string, max?: number): number {
  const value = parsePositiveInt(raw, label, max);
  if (value === undefined) throw new Error(`invalid ${label}: a positive whole number is required`);
  return value;
}

export function normalizePosix(filePath: string): string {
  const normalized = filePath.split(path.sep).join("/").replace(/^\.\//, "");
  return normalized === "" ? "." : normalized;
}

export function matchGlob(candidate: string, pattern: string): boolean {
  const text = normalizePosix(candidate);
  const glob = normalizePosix(pattern);
  const segments = glob.split("/");
  const parts = text.split("/");
  const memo = new Map<number, boolean>();
  const matchSegment = (word: string, pat: string): boolean => {
    let wi = 0;
    let pi = 0;
    let starPi = -1;
    let starWi = -1;
    while (wi < word.length) {
      if (pi < pat.length && (pat[pi] === "?" || pat[pi] === word[wi])) {
        wi += 1;
        pi += 1;
      } else if (pi < pat.length && pat[pi] === "*") {
        starPi = pi;
        starWi = wi;
        pi += 1;
      } else if (starPi !== -1) {
        pi = starPi + 1;
        starWi += 1;
        wi = starWi;
      } else {
        return false;
      }
    }
    while (pi < pat.length && pat[pi] === "*") pi += 1;
    return pi === pat.length;
  };
  const walk = (pi: number, si: number): boolean => {
    const key = pi * (segments.length + 1) + si;
    const cached = memo.get(key);
    if (cached !== undefined) return cached;
    let matched = false;
    if (si === segments.length) {
      matched = pi === parts.length;
    } else if (segments[si] === "**") {
      matched = walk(pi, si + 1) || (pi < parts.length && walk(pi + 1, si));
    } else if (pi < parts.length && matchSegment(parts[pi] as string, segments[si] as string)) {
      matched = walk(pi + 1, si + 1);
    }
    memo.set(key, matched);
    return matched;
  };
  return walk(0, 0);
}

export function parseRunnerArgs(
  argv: string[],
  env: NodeJS.ProcessEnv = process.env,
  cwd: string = process.cwd(),
): RunnerOptions {
  const roots: string[] = [];
  const explicitPaths: string[] = [];
  const excludes: string[] = [];
  const bunArgs: string[] = [];
  let jobs = parsePositiveInt(env["ARDIA_TEST_JOBS"], "ARDIA_TEST_JOBS") ?? Math.max(1, os.availableParallelism());
  let fileTimeoutMs = parsePositiveInt(env["ARDIA_TEST_FILE_TIMEOUT_MS"], "ARDIA_TEST_FILE_TIMEOUT_MS", MAX_TIMER_MS) ?? DEFAULT_FILE_TIMEOUT_MS;
  let postSummaryGraceMs =
    parsePositiveInt(env["ARDIA_TEST_POST_SUMMARY_GRACE_MS"], "ARDIA_TEST_POST_SUMMARY_GRACE_MS", MAX_TIMER_MS) ?? DEFAULT_POST_SUMMARY_GRACE_MS;
  let passWithNoTests = false;
  let passthroughOnly = false;

  const takeValue = (flag: string, index: number): [string, number] => {
    const next = argv[index + 1];
    if (next === undefined) throw new Error(`${flag} requires a value`);
    return [next, index + 1];
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i] as string;
    if (passthroughOnly) {
      bunArgs.push(arg);
      continue;
    }
    if (arg === "--") {
      passthroughOnly = true;
      continue;
    }
    if (arg === "--pass-with-no-tests") {
      passWithNoTests = true;
      bunArgs.push(arg);
      continue;
    }
    if (arg.startsWith("--root=")) {
      roots.push(arg.slice("--root=".length));
      continue;
    }
    if (arg === "--root") {
      const [val, nextIdx] = takeValue(arg, i);
      roots.push(val);
      i = nextIdx;
      continue;
    }
    if (arg.startsWith("--exclude=")) {
      excludes.push(arg.slice("--exclude=".length));
      continue;
    }
    if (arg === "--exclude") {
      const [val, nextIdx] = takeValue(arg, i);
      excludes.push(val);
      i = nextIdx;
      continue;
    }
    if (arg.startsWith("--jobs=")) {
      jobs = requirePositiveInt(arg.slice("--jobs=".length), "--jobs");
      continue;
    }
    if (arg === "--jobs" || arg === "-j") {
      const [val, nextIdx] = takeValue(arg, i);
      jobs = requirePositiveInt(val, arg);
      i = nextIdx;
      continue;
    }
    if (arg.startsWith("--file-timeout=")) {
      fileTimeoutMs = requirePositiveInt(arg.slice("--file-timeout=".length), "--file-timeout", MAX_TIMER_MS);
      continue;
    }
    if (arg === "--file-timeout") {
      const [val, nextIdx] = takeValue(arg, i);
      fileTimeoutMs = requirePositiveInt(val, arg, MAX_TIMER_MS);
      i = nextIdx;
      continue;
    }
    if (arg.startsWith("--post-summary-grace=")) {
      postSummaryGraceMs = requirePositiveInt(arg.slice("--post-summary-grace=".length), "--post-summary-grace", MAX_TIMER_MS);
      continue;
    }
    if (arg === "--post-summary-grace") {
      const [val, nextIdx] = takeValue(arg, i);
      postSummaryGraceMs = requirePositiveInt(val, arg, MAX_TIMER_MS);
      i = nextIdx;
      continue;
    }
    if (arg.startsWith("-")) {
      const flagName = arg.split("=", 1)[0] as string;
      if (REJECTED_BUN_FLAGS.has(flagName)) throw new Error(`${flagName} is not supported: the runner already runs each file in its own process`);
      bunArgs.push(arg);
      if (!arg.includes("=") && BUN_TEST_VALUE_FLAGS.has(arg)) {
        const [val, nextIdx] = takeValue(arg, i);
        bunArgs.push(val);
        i = nextIdx;
      }
      continue;
    }
    explicitPaths.push(arg);
  }

  return { roots, explicitPaths, excludes, jobs, fileTimeoutMs, postSummaryGraceMs, passWithNoTests, bunArgs, cwd };
}

export function discoverTestFiles(options: Pick<RunnerOptions, "roots" | "explicitPaths" | "excludes" | "cwd">): string[] {
  const targets = options.explicitPaths.length > 0 ? options.explicitPaths : options.roots.length > 0 ? options.roots : ["./tests"];
  const seen = new Set<string>();
  const sizes = new Map<string, number>();

  const considerFile = (absPath: string) => {
    const rel = normalizePosix(path.relative(options.cwd, absPath));
    if (!TEST_FILE_RE.test(rel)) return;
    if (options.excludes.some((pattern) => matchGlob(rel, pattern))) return;
    if (seen.has(rel)) return;
    seen.add(rel);
    try {
      sizes.set(rel, fs.statSync(absPath).size);
    } catch {
      sizes.set(rel, 0);
    }
  };

  const walk = (dirPath: string) => {
    const entries = fs.readdirSync(dirPath, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name));
    for (const entry of entries) {
      if (entry.name === "node_modules" || entry.name === ".git") continue;
      const full = path.join(dirPath, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.isFile()) considerFile(full);
    }
  };

  for (const target of targets) {
    const resolved = path.resolve(options.cwd, target);
    const stat = fs.statSync(resolved);
    if (stat.isDirectory()) walk(resolved);
    else if (stat.isFile()) {
      const rel = normalizePosix(path.relative(options.cwd, resolved));
      if (!seen.has(rel)) {
        seen.add(rel);
        sizes.set(rel, stat.size);
      }
    }
  }

  return [...seen].sort((a, b) => {
    const diff = (sizes.get(b) ?? 0) - (sizes.get(a) ?? 0);
    return diff !== 0 ? diff : a.localeCompare(b);
  });
}

function signalGroup(pid: number | undefined, sig: NodeJS.Signals, fallbackToPid = true): void {
  if (pid === undefined || pid <= 0) return;
  try {
    process.kill(-pid, sig);
  } catch {
    if (!fallbackToPid) return;
    try {
      process.kill(pid, sig);
    } catch {}
  }
}

function runQuickCommand(command: string, args: string[], timeoutMs: number): Promise<string> {
  return new Promise<string>((resolve) => {
    let settled = false;
    const chunks: Buffer[] = [];
    let bytes = 0;
    const child = spawn(command, args, { stdio: ["ignore", "pipe", "ignore"] });
    const done = () => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolve(Buffer.concat(chunks).toString("utf8"));
    };
    const timer = setTimeout(() => {
      try {
        child.kill("SIGKILL");
      } catch {}
      child.stdout.destroy();
      child.unref();
      done();
    }, timeoutMs);
    timer.unref();
    child.stdout.on("data", (chunk: Buffer) => {
      if (bytes >= 256 * 1024) return;
      chunks.push(chunk);
      bytes += chunk.length;
    });
    child.once("error", done);
    child.once("close", done);
  });
}

function readLinuxOpenHandles(pid: number): string[] {
  const fdDir = `/proc/${pid}/fd`;
  let entries: string[];
  try {
    entries = fs.readdirSync(fdDir);
  } catch {
    return [];
  }
  const handles: string[] = [];
  for (const entry of entries) {
    if (entry === "0" || entry === "1" || entry === "2") continue;
    try {
      const target = fs.readlinkSync(path.join(fdDir, entry));
      handles.push(`fd${entry} -> ${target}`);
      if (handles.length >= MAX_DIAGNOSTIC_ITEMS) break;
    } catch {}
  }
  return handles;
}

export async function diagnoseHungProcess(pid: number | undefined, timeoutMs = DIAGNOSE_TIMEOUT_MS): Promise<string | null> {
  if (pid === undefined || pid <= 0) return null;
  const sections: string[] = [];

  const psOut = await runQuickCommand("ps", ["-eo", "pid=,ppid=,pgid=,stat=,command="], timeoutMs);
  if (psOut.trim().length > 0) {
    type ProcRow = { pid: number; ppid: number; pgid: number; stat: string; command: string };
    const rows: ProcRow[] = [];
    for (const rawLine of psOut.split("\n")) {
      const match = /^\s*(\d+)\s+(\d+)\s+(\d+)\s+(\S+)\s+(.*)$/.exec(rawLine);
      if (match === null) continue;
      rows.push({
        pid: Number(match[1]),
        ppid: Number(match[2]),
        pgid: Number(match[3]),
        stat: match[4] as string,
        command: (match[5] as string).trim(),
      });
    }
    const related = new Set<number>([pid]);
    let grew = true;
    while (grew) {
      grew = false;
      for (const row of rows) {
        if (!related.has(row.pid) && (row.pgid === pid || related.has(row.ppid))) {
          related.add(row.pid);
          grew = true;
        }
      }
    }
    const matched = rows
      .filter((row) => related.has(row.pid))
      .slice(0, MAX_DIAGNOSTIC_ITEMS)
      .map((row) => `  pid=${row.pid} ppid=${row.ppid} pgid=${row.pgid} stat=${row.stat} cmd=${row.command}`);
    if (matched.length > 0) sections.push(`processes:\n${matched.join("\n")}`);
  }

  let handles: string[] = [];
  if (process.platform === "linux") {
    handles = readLinuxOpenHandles(pid);
  } else if (LSOF_BIN !== undefined) {
    const lsofOut = await runQuickCommand(LSOF_BIN, ["-nP", "-p", String(pid)], timeoutMs);
    handles = lsofOut
      .split("\n")
      .slice(1)
      .filter((line) => /\b(IPv4|IPv6|unix|PIPE|FIFO|KQUEUE)\b/.test(line))
      .slice(0, MAX_DIAGNOSTIC_ITEMS)
      .map((line) => line.trim());
  }
  if (handles.length > 0) sections.push(`handles:\n${handles.map((item) => `  ${item}`).join("\n")}`);

  return sections.length > 0 ? sections.join("\n") : null;
}

export function runTestFile(
  file: string,
  options: {
    bunPath: string;
    cwd: string;
    bunArgs: string[];
    fileTimeoutMs: number;
    postSummaryGraceMs?: number;
    diagnoseTimeoutMs?: number;
    env?: NodeJS.ProcessEnv;
    activePids?: Set<number>;
    postExitDrainMs?: number;
    killEscalationMs?: number;
  },
): Promise<FileResult> {
  const startedAt = performance.now();
  const postExitDrainMs = options.postExitDrainMs ?? POST_EXIT_DRAIN_MS;
  const killEscalationMs = options.killEscalationMs ?? KILL_ESCALATION_MS;
  const postSummaryGraceMs = options.postSummaryGraceMs ?? DEFAULT_POST_SUMMARY_GRACE_MS;
  const diagnoseTimeoutMs = options.diagnoseTimeoutMs ?? DIAGNOSE_TIMEOUT_MS;

  return new Promise<FileResult>((resolve) => {
    const targetFile = path.isAbsolute(file) || file.startsWith(".") ? file : `./${file}`;
    const child = spawn(options.bunPath, ["test", ...options.bunArgs, targetFile], {
      cwd: options.cwd,
      env: options.env ?? process.env,
      detached: true,
      stdio: ["ignore", "pipe", "pipe"],
    });

    const pid = child.pid;
    if (pid !== undefined) options.activePids?.add(pid);

    const chunks: Buffer[] = [];
    let capturedBytes = 0;
    let truncated = false;
    let stdoutTail = "";
    let stderrTail = "";
    let settled = false;
    let terminating = false;
    let exited = false;
    let timedOut = false;
    let hungAfterReport = false;
    let drainedAfterExit = false;
    let diagnostics: string | null = null;
    let exitCode: number | null = null;
    let exitSignal: NodeJS.Signals | null = null;
    let postSummaryTimer: ReturnType<typeof setTimeout> | null = null;
    let escalationTimer: ReturnType<typeof setTimeout> | null = null;
    let drainTimer: ReturnType<typeof setTimeout> | null = null;

    const cleanupTimers = () => {
      clearTimeout(timeoutTimer);
      if (postSummaryTimer !== null) clearTimeout(postSummaryTimer);
      if (escalationTimer !== null) clearTimeout(escalationTimer);
      if (drainTimer !== null) clearTimeout(drainTimer);
    };

    const finish = (spawnError: string | null) => {
      if (settled) return;
      settled = true;
      cleanupTimers();
      if (pid !== undefined) options.activePids?.delete(pid);
      resolve({
        file,
        code: exitCode,
        signal: exitSignal,
        timedOut,
        hungAfterReport,
        spawnError,
        drainedAfterExit,
        diagnostics,
        elapsedMs: Math.round(performance.now() - startedAt),
        pid,
        output: Buffer.concat(chunks).toString("utf8"),
      });
    };

    const triggerHang = (afterReport: boolean) => {
      if (settled || terminating || exited) return;
      terminating = true;
      timedOut = true;
      hungAfterReport = afterReport;
      clearTimeout(timeoutTimer);
      if (postSummaryTimer !== null) {
        clearTimeout(postSummaryTimer);
        postSummaryTimer = null;
      }
      void diagnoseHungProcess(pid, diagnoseTimeoutMs)
        .catch(() => null)
        .then((diag) => {
          if (settled || exited) return;
          diagnostics = diag;
          signalGroup(pid, "SIGTERM");
          escalationTimer = setTimeout(() => {
            signalGroup(pid, "SIGKILL");
            child.stdout.destroy();
            child.stderr.destroy();
            child.unref();
            finish(null);
          }, killEscalationMs);
        });
    };

    const append = (stream: "stdout" | "stderr", chunk: Buffer) => {
      if (!terminating && !exited && postSummaryTimer === null) {
        const text = chunk.toString("utf8");
        const nextTail = ((stream === "stdout" ? stdoutTail : stderrTail) + text).slice(-SUMMARY_TAIL_CHARS);
        if (stream === "stdout") stdoutTail = nextTail;
        else stderrTail = nextTail;
        if (SUMMARY_LINE_RE.test(nextTail.replace(ANSI_RE, ""))) {
          postSummaryTimer = setTimeout(() => triggerHang(true), postSummaryGraceMs);
        }
      }
      if (truncated) return;
      if (capturedBytes + chunk.length > MAX_CAPTURE_BYTES) {
        const remaining = Math.max(0, MAX_CAPTURE_BYTES - capturedBytes);
        if (remaining > 0) chunks.push(chunk.subarray(0, remaining));
        chunks.push(Buffer.from("\n[output truncated at 16 MiB]\n", "utf8"));
        capturedBytes = MAX_CAPTURE_BYTES;
        truncated = true;
        return;
      }
      chunks.push(chunk);
      capturedBytes += chunk.length;
    };

    child.stdout.on("data", (chunk: Buffer) => append("stdout", chunk));
    child.stderr.on("data", (chunk: Buffer) => append("stderr", chunk));

    const timeoutTimer = setTimeout(() => triggerHang(false), options.fileTimeoutMs);

    child.once("error", (error) => {
      signalGroup(pid, "SIGKILL", false);
      child.stdout.destroy();
      child.stderr.destroy();
      child.unref();
      finish(error.message);
    });

    child.once("exit", (code, signal) => {
      exited = true;
      exitCode = code;
      exitSignal = signal;
      clearTimeout(timeoutTimer);
      if (postSummaryTimer !== null) clearTimeout(postSummaryTimer);
      if (escalationTimer !== null) clearTimeout(escalationTimer);
      signalGroup(pid, "SIGKILL", false);
      drainTimer = setTimeout(() => {
        if (!timedOut) drainedAfterExit = true;
        child.stdout.destroy();
        child.stderr.destroy();
        child.unref();
        finish(null);
      }, postExitDrainMs);
    });

    child.once("close", (code, signal) => {
      if (exitCode === null && exitSignal === null) {
        exitCode = code;
        exitSignal = signal;
      }
      finish(null);
    });
  });
}

const NO_NAME_MATCH_RE = /^error: regex .* matched 0 tests\. Searched 1 file/m;
const ANSI_RE = /\x1b\[[0-9;]*m/g;

export function noTestsMatched(result: FileResult): boolean {
  if (result.timedOut || result.spawnError !== null || result.signal !== null || result.code !== 1) return false;
  return NO_NAME_MATCH_RE.test(result.output.replace(ANSI_RE, ""));
}

export function fileFailed(result: FileResult): boolean {
  if (noTestsMatched(result)) return false;
  return result.timedOut || result.spawnError !== null || result.signal !== null || result.code !== 0;
}

export async function runSuite(
  files: string[],
  options: {
    bunPath?: string;
    cwd: string;
    jobs: number;
    fileTimeoutMs: number;
    postSummaryGraceMs?: number;
    diagnoseTimeoutMs?: number;
    bunArgs: string[];
    env?: NodeJS.ProcessEnv;
    onFileComplete?: (result: FileResult, completed: number, total: number) => void;
    installSignalHandlers?: boolean;
    postExitDrainMs?: number;
    killEscalationMs?: number;
  },
): Promise<SuiteResult> {
  const startedAt = performance.now();
  const bunPath = options.bunPath ?? process.execPath;
  const activePids = new Set<number>();
  const results: FileResult[] = [];
  let nextIndex = 0;
  let completed = 0;
  let abortedSignal: NodeJS.Signals | null = null;

  let abortKillTimer: ReturnType<typeof setTimeout> | null = null;

  const onSignal = (sig: NodeJS.Signals) => {
    if (abortedSignal !== null) {
      for (const pid of activePids) signalGroup(pid, "SIGKILL");
      return;
    }
    abortedSignal = sig;
    for (const pid of activePids) signalGroup(pid, "SIGTERM");
    abortKillTimer = setTimeout(() => {
      for (const pid of activePids) signalGroup(pid, "SIGKILL");
    }, 1000);
    abortKillTimer.unref();
  };

  if (options.installSignalHandlers) {
    process.on("SIGINT", onSignal);
    process.on("SIGTERM", onSignal);
  }

  try {
    const workerCount = Math.min(Math.max(1, options.jobs), Math.max(1, files.length));
    const worker = async () => {
      while (abortedSignal === null) {
        const index = nextIndex;
        if (index >= files.length) return;
        nextIndex += 1;
        const file = files[index] as string;
        const runOpts = {
          bunPath,
          cwd: options.cwd,
          bunArgs: options.bunArgs,
          fileTimeoutMs: options.fileTimeoutMs,
          activePids,
          ...(options.postSummaryGraceMs !== undefined ? { postSummaryGraceMs: options.postSummaryGraceMs } : {}),
          ...(options.diagnoseTimeoutMs !== undefined ? { diagnoseTimeoutMs: options.diagnoseTimeoutMs } : {}),
          ...(options.env !== undefined ? { env: options.env } : {}),
          ...(options.postExitDrainMs !== undefined ? { postExitDrainMs: options.postExitDrainMs } : {}),
          ...(options.killEscalationMs !== undefined ? { killEscalationMs: options.killEscalationMs } : {}),
        };
        const result = await runTestFile(file, runOpts);
        results.push(result);
        completed += 1;
        options.onFileComplete?.(result, completed, files.length);
      }
    };
    await Promise.all(Array.from({ length: workerCount }, () => worker()));
  } finally {
    if (abortKillTimer !== null) clearTimeout(abortKillTimer);
    if (options.installSignalHandlers) {
      process.off("SIGINT", onSignal);
      process.off("SIGTERM", onSignal);
    }
    for (const pid of activePids) signalGroup(pid, "SIGKILL");
  }

  return {
    results,
    elapsedMs: Math.round(performance.now() - startedAt),
    abortedSignal,
  };
}

function formatResult(result: FileResult): string {
  if (noTestsMatched(result)) return "";
  const lines: string[] = [];
  if (result.output.length > 0) {
    lines.push(result.output.endsWith("\n") ? result.output : `${result.output}\n`);
  }
  if (result.timedOut) {
    lines.push(
      result.hungAfterReport
        ? `FAIL ${result.file}: hung after reporting tests and did not exit within grace window (${result.elapsedMs}ms total, pid ${result.pid ?? "unknown"}, process group killed)\n`
        : `FAIL ${result.file}: timed out after ${result.elapsedMs}ms (pid ${result.pid ?? "unknown"}, process group killed)\n`,
    );
    if (result.diagnostics !== null) lines.push(`DIAG ${result.file}:\n${result.diagnostics}\n`);
  } else if (result.spawnError !== null) {
    lines.push(`FAIL ${result.file}: spawn error: ${result.spawnError}\n`);
  } else if (result.signal !== null) {
    lines.push(`FAIL ${result.file}: terminated by ${result.signal} after ${result.elapsedMs}ms\n`);
  } else if (result.code !== 0) {
    lines.push(`FAIL ${result.file}: exited with code ${result.code} after ${result.elapsedMs}ms\n`);
  } else if (result.drainedAfterExit) {
    lines.push(`NOTE ${result.file}: closed stdio after exit because a detached descendant kept stdout or stderr open\n`);
  }
  return lines.join("");
}

async function main(): Promise<void> {
  const options = parseRunnerArgs(process.argv.slice(2));
  const files = discoverTestFiles(options);
  if (files.length === 0) {
    if (options.passWithNoTests) return;
    process.stderr.write("test-runner: no test files matched\n");
    process.exitCode = 1;
    return;
  }

  const suite = await runSuite(files, {
    cwd: options.cwd,
    jobs: options.jobs,
    fileTimeoutMs: options.fileTimeoutMs,
    postSummaryGraceMs: options.postSummaryGraceMs,
    bunArgs: options.bunArgs,
    installSignalHandlers: true,
    onFileComplete: (result) => {
      const rendered = formatResult(result);
      if (rendered.length > 0) process.stderr.write(rendered);
    },
  });

  if (suite.abortedSignal !== null) {
    process.stderr.write(`\ntest-runner: aborted by ${suite.abortedSignal}\n`);
    process.exitCode = suite.abortedSignal === "SIGINT" ? 130 : 143;
    return;
  }

  const failed = suite.results.filter(fileFailed);
  const timedOut = failed.filter((r) => r.timedOut);
  const unmatched = suite.results.filter(noTestsMatched);
  const seconds = (suite.elapsedMs / 1000).toFixed(2);
  const unmatchedNote = unmatched.length > 0 ? `, ${unmatched.length} with no test matching the name filter` : "";
  process.stderr.write(
    `\n${suite.results.length - failed.length - unmatched.length} of ${suite.results.length} test files passed (${failed.length} failed, ${timedOut.length} timed out${unmatchedNote}) in ${seconds}s [${Math.min(options.jobs, files.length)} workers]\n`,
  );
  if (unmatched.length === suite.results.length && !options.passWithNoTests) {
    process.stderr.write("test-runner: no test in any file matched the name filter\n");
    process.exitCode = 1;
    return;
  }
  if (failed.length > 0) {
    for (const item of failed) {
      const reason = item.timedOut
        ? item.hungAfterReport
          ? `hung after reporting (${item.elapsedMs}ms)`
          : `timed out after ${item.elapsedMs}ms`
        : item.spawnError !== null
          ? `spawn error: ${item.spawnError}`
          : item.signal !== null
            ? `signal ${item.signal}`
            : `exit ${item.code}`;
      process.stderr.write(`  FAIL ${item.file} (${reason})\n`);
    }
    process.exitCode = 1;
  }
}

const isEntrypoint =
  process.argv[1] !== undefined &&
  fs.existsSync(process.argv[1]) &&
  fs.realpathSync(process.argv[1]) === fs.realpathSync(fileURLToPath(import.meta.url));
if (isEntrypoint) {
  main().catch((error: unknown) => {
    process.stderr.write(`test-runner: ${error instanceof Error ? error.stack ?? error.message : String(error)}\n`);
    process.exitCode = 1;
  });
}
