import { afterEach, describe, expect, test } from "bun:test";
import { spawn } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { discoverTestFiles, fileFailed, matchGlob, noTestsMatched, parseRunnerArgs, runSuite } from "../scripts/test-runner.ts";
import { killPidIfCommandMatches } from "./reap-pid.ts";

const TS_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

const cleanups: (() => void)[] = [];

afterEach(() => {
  for (const fn of cleanups.splice(0).reverse()) {
    try {
      fn();
    } catch {}
  }
});

function makeScratch(prefix: string): string {
  const dir = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), prefix)));
  cleanups.push(() => fs.rmSync(dir, { recursive: true, force: true }));
  return dir;
}

function alive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

async function until(check: () => boolean, ms: number): Promise<boolean> {
  const deadline = performance.now() + ms;
  while (performance.now() < deadline) {
    if (check()) return true;
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
  return check();
}

describe("package.json test runner guard", () => {
  test("no package.json script uses bun test --parallel, avoiding Bun 1.3.14 isolate+spawnSync deadlocks", () => {
    const pkg = JSON.parse(fs.readFileSync(path.join(TS_DIR, "package.json"), "utf8")) as { scripts?: Record<string, string> };
    const scripts = pkg.scripts ?? {};
    for (const [name, command] of Object.entries(scripts)) {
      expect(command, `script ${name} must not use bun test --parallel`).not.toMatch(/\bbun\s+test\b[^\n]*--parallel\b/);
    }
    expect(scripts["test"]).toContain("scripts/test-runner.ts");
    expect(scripts["test:parity"]).toContain("scripts/test-runner.ts");
  });
});

describe("test-runner argument and glob handling", () => {
  test("matchGlob matches exact paths, wildcards, and recursive prefixes", () => {
    expect(matchGlob("tests/parity/parity.test.ts", "tests/parity/**")).toBe(true);
    expect(matchGlob("tests/parity/sub/a.test.ts", "tests/parity/**")).toBe(true);
    expect(matchGlob("tests/parity.test.ts", "tests/parity/**")).toBe(false);
    expect(matchGlob("tests/m3/replay-corpus.test.ts", "tests/m3/replay-corpus.test.ts")).toBe(true);
    expect(matchGlob("tests/m3/other.test.ts", "tests/m3/replay-corpus.test.ts")).toBe(false);
    expect(matchGlob("tests/a1.test.ts", "tests/a?.test.ts")).toBe(true);
    expect(matchGlob("tests/a12.test.ts", "tests/a?.test.ts")).toBe(false);
  });

  test("parseRunnerArgs parses flags, env overrides, and forwards bun test args", () => {
    const parsed = parseRunnerArgs(
      ["--root=./tests", "--exclude=tests/parity/**", "--jobs=4", "--file-timeout=12000", "--post-summary-grace=2500", "-t", "smoke", "--", "--bail"],
      {},
      TS_DIR,
    );
    expect(parsed.roots).toEqual(["./tests"]);
    expect(parsed.excludes).toEqual(["tests/parity/**"]);
    expect(parsed.jobs).toBe(4);
    expect(parsed.fileTimeoutMs).toBe(12_000);
    expect(parsed.postSummaryGraceMs).toBe(2_500);
    expect(parsed.bunArgs).toEqual(["-t", "smoke", "--bail"]);

    const fromEnv = parseRunnerArgs(
      ["--root", "./tests"],
      { ARDIA_TEST_JOBS: "3", ARDIA_TEST_FILE_TIMEOUT_MS: "45000", ARDIA_TEST_POST_SUMMARY_GRACE_MS: "3500" },
      TS_DIR,
    );
    expect(fromEnv.jobs).toBe(3);
    expect(fromEnv.fileTimeoutMs).toBe(45_000);
    expect(fromEnv.postSummaryGraceMs).toBe(3_500);

    expect(() => parseRunnerArgs(["--jobs=0"], {}, TS_DIR)).toThrow("invalid --jobs");
    expect(() => parseRunnerArgs(["--jobs="], {}, TS_DIR)).toThrow("invalid --jobs");
    expect(() => parseRunnerArgs(["--jobs", ""], {}, TS_DIR)).toThrow("invalid --jobs");
    expect(() => parseRunnerArgs(["--file-timeout="], {}, TS_DIR)).toThrow("invalid --file-timeout");
    expect(() => parseRunnerArgs(["--file-timeout=2147483648"], {}, TS_DIR)).toThrow("exceeds maximum");
    expect(() => parseRunnerArgs(["--post-summary-grace=2147483648"], {}, TS_DIR)).toThrow("exceeds maximum");
    expect(parseRunnerArgs([], { ARDIA_TEST_JOBS: "", ARDIA_TEST_FILE_TIMEOUT_MS: "", ARDIA_TEST_POST_SUMMARY_GRACE_MS: "" }, TS_DIR).jobs).toBeGreaterThan(0);
    expect(() => parseRunnerArgs(["--file-timeout=abc"], {}, TS_DIR)).toThrow("invalid --file-timeout");
  });

  test("parseRunnerArgs keeps the values of bun test flags out of the file list and refuses in-process parallelism", () => {
    const parsed = parseRunnerArgs(["--preload", "./setup.ts", "--seed", "7", "--reporter=dots", "tests/a.test.ts"], {}, TS_DIR);
    expect(parsed.bunArgs).toEqual(["--preload", "./setup.ts", "--seed", "7", "--reporter=dots"]);
    expect(parsed.explicitPaths).toEqual(["tests/a.test.ts"]);
    expect(() => parseRunnerArgs(["--seed"], {}, TS_DIR)).toThrow("--seed requires a value");
    expect(() => parseRunnerArgs(["--parallel"], {}, TS_DIR)).toThrow("--parallel is not supported");
    expect(() => parseRunnerArgs(["--parallel=4"], {}, TS_DIR)).toThrow("--parallel is not supported");
    expect(() => parseRunnerArgs(["--isolate"], {}, TS_DIR)).toThrow("--isolate is not supported");
  });

  test("discoverTestFiles excludes ignored paths and orders larger files first", () => {
    const dir = makeScratch("ardia-tr-disc-");
    fs.mkdirSync(path.join(dir, "tests", "parity"), { recursive: true });
    fs.mkdirSync(path.join(dir, "tests", "m3"), { recursive: true });
    fs.writeFileSync(path.join(dir, "tests", "small.test.ts"), "export {};\n");
    fs.writeFileSync(path.join(dir, "tests", "large.test.ts"), `${"x".repeat(512)}\n`);
    fs.writeFileSync(path.join(dir, "tests", "helper.ts"), "export {};\n");
    fs.writeFileSync(path.join(dir, "tests", "parity", "skip.test.ts"), "export {};\n");
    fs.writeFileSync(path.join(dir, "tests", "m3", "replay-corpus.test.ts"), "export {};\n");

    const found = discoverTestFiles({
      roots: ["./tests"],
      explicitPaths: [],
      excludes: ["tests/parity/**", "tests/m3/replay-corpus.test.ts"],
      cwd: dir,
    });
    expect(found).toEqual(["tests/large.test.ts", "tests/small.test.ts"]);

    const explicit = discoverTestFiles({
      roots: ["./tests"],
      explicitPaths: ["tests/small.test.ts"],
      excludes: ["tests/parity/**"],
      cwd: dir,
    });
    expect(explicit).toEqual(["tests/small.test.ts"]);
  });
});

describe("test cleanup only kills the process it started", () => {
  test("killPidIfCommandMatches leaves a live process alone when its command does not match, and kills it when it does", async () => {
    const child = spawn("/bin/sleep", ["37"], { stdio: "ignore" });
    const pid = child.pid as number;
    cleanups.push(() => {
      if (alive(pid)) process.kill(pid, "SIGKILL");
    });
    const exited = new Promise((resolve) => child.once("exit", resolve));
    expect(killPidIfCommandMatches(pid, /^not-sleep/)).toBe(false);
    expect(alive(pid)).toBe(true);
    expect(killPidIfCommandMatches(pid, /sleep 37$/)).toBe(true);
    await exited;
    expect(killPidIfCommandMatches(pid, /sleep 37$/)).toBe(false);
    expect(killPidIfCommandMatches(process.pid, /./)).toBe(false);
    expect(killPidIfCommandMatches("12", /./)).toBe(false);
  });
});

describe("test-runner process isolation, timeout, and pipe hygiene", () => {
  test("runs passing and failing files in separate processes and reports failures accurately", async () => {
    const dir = makeScratch("ardia-tr-basic-");
    fs.writeFileSync(
      path.join(dir, "ok.test.ts"),
      'import { expect, test } from "bun:test";\ntest("passes", () => { expect(2 + 2).toBe(4); });\n',
    );
    fs.writeFileSync(
      path.join(dir, "bad.test.ts"),
      'import { expect, test } from "bun:test";\ntest("fails", () => { expect(1).toBe(2); });\n',
    );

    const suite = await runSuite(["ok.test.ts", "bad.test.ts"], {
      cwd: dir,
      jobs: 2,
      fileTimeoutMs: 20_000,
      bunArgs: [],
    });
    expect(suite.abortedSignal).toBeNull();
    const byFile = new Map(suite.results.map((r) => [r.file, r]));
    expect(fileFailed(byFile.get("ok.test.ts")!)).toBe(false);
    expect(fileFailed(byFile.get("bad.test.ts")!)).toBe(true);
    expect(byFile.get("bad.test.ts")!.code).not.toBe(0);
  }, 30_000);

  test("a name filter that matches nothing in one file does not fail that file, as with a single bun test process", async () => {
    const dir = makeScratch("ardia-tr-filter-");
    fs.writeFileSync(
      path.join(dir, "match.test.ts"),
      'import { expect, test } from "bun:test";\ntest("needle passes", () => { expect(1).toBe(1); });\n',
    );
    fs.writeFileSync(
      path.join(dir, "other.test.ts"),
      'import { expect, test } from "bun:test";\ntest("haystack fails", () => { expect(1).toBe(2); });\n',
    );
    fs.writeFileSync(
      path.join(dir, "bad.test.ts"),
      'import { expect, test } from "bun:test";\ntest("needle fails", () => { expect(1).toBe(2); });\n',
    );

    const suite = await runSuite(["match.test.ts", "other.test.ts", "bad.test.ts"], {
      cwd: dir,
      jobs: 3,
      fileTimeoutMs: 20_000,
      bunArgs: ["-t", "needle"],
    });
    const byFile = new Map(suite.results.map((r) => [r.file, r]));
    expect([fileFailed(byFile.get("match.test.ts")!), noTestsMatched(byFile.get("match.test.ts")!)]).toEqual([false, false]);
    expect([fileFailed(byFile.get("other.test.ts")!), noTestsMatched(byFile.get("other.test.ts")!)]).toEqual([false, true]);
    expect([fileFailed(byFile.get("bad.test.ts")!), noTestsMatched(byFile.get("bad.test.ts")!)]).toEqual([true, false]);
  }, 30_000);

  test("enforces per-file timeout and reaps the hung worker's child process group", async () => {
    const dir = makeScratch("ardia-tr-timeout-");
    const pidFile = path.join(dir, "child.pid");
    cleanups.push(() => {
      try {
        const pid = Number(fs.readFileSync(pidFile, "utf8").trim());
        if (pid > 0 && alive(pid)) process.kill(pid, "SIGKILL");
      } catch {}
    });
    fs.writeFileSync(
      path.join(dir, "hang.test.ts"),
      [
        'import { test } from "bun:test";',
        'import { spawn } from "node:child_process";',
        'import fs from "node:fs";',
        'test("hangs with a child in its process group", async () => {',
        '  const child = spawn("/bin/sleep", ["60"], { stdio: "ignore" });',
        `  fs.writeFileSync(${JSON.stringify(pidFile)}, String(child.pid));`,
        "  await new Promise(() => {});",
        "}, 60_000);",
        "",
      ].join("\n"),
    );

    const suite = await runSuite(["hang.test.ts"], {
      cwd: dir,
      jobs: 1,
      fileTimeoutMs: 800,
      killEscalationMs: 300,
      bunArgs: [],
    });
    const res = suite.results[0]!;
    expect(res.timedOut).toBe(true);
    expect(res.hungAfterReport).toBe(false);
    expect(fileFailed(res)).toBe(true);
    expect(res.elapsedMs).toBeLessThan(10_000);
    expect(res.diagnostics).not.toBeNull();
    expect(res.diagnostics).toContain("processes:");
    expect(res.diagnostics).toContain("sleep");
    expect(fs.existsSync(pidFile)).toBe(true);
    const childPid = Number(fs.readFileSync(pidFile, "utf8").trim());
    expect(childPid).toBeGreaterThan(0);
    expect(await until(() => !alive(childPid), 3_000)).toBe(true);
  }, 30_000);

  test("kills a worker that hangs after reporting its test summary and diagnoses open handles and children", async () => {
    const dir = makeScratch("ardia-tr-post-summary-");
    const pidFile = path.join(dir, "child.pid");
    cleanups.push(() => {
      try {
        const pid = Number(fs.readFileSync(pidFile, "utf8").trim());
        if (pid > 0 && alive(pid)) process.kill(pid, "SIGKILL");
      } catch {}
    });
    const fakeScript = path.join(dir, "fake-worker.js");
    fs.writeFileSync(
      fakeScript,
      [
        'const { spawn } = require("node:child_process");',
        'const fs = require("node:fs");',
        'const net = require("node:net");',
        'const server = net.createServer();',
        'server.listen(0, "127.0.0.1", () => {',
        '  const child = spawn("/bin/sleep", ["60"], { stdio: "ignore" });',
        `  fs.writeFileSync(${JSON.stringify(pidFile)}, String(child.pid));`,
        '  process.stderr.write("(pass) simulated test [1.00ms]\\n\\n 1 pass\\n 0 fail\\nRan 1 test across 1 file. [10.00ms]\\n");',
        '});',
        'setInterval(() => {}, 1000);',
        "",
      ].join("\n"),
    );
    const fakeBun = path.join(dir, "fake-bun");
    fs.writeFileSync(fakeBun, `#!/bin/sh\nexec ${JSON.stringify(process.execPath)} ${JSON.stringify(fakeScript)}\n`, { mode: 0o755 });
    fs.writeFileSync(path.join(dir, "post-hang.test.ts"), "export {};\n");

    const suite = await runSuite(["post-hang.test.ts"], {
      bunPath: fakeBun,
      cwd: dir,
      jobs: 1,
      fileTimeoutMs: 30_000,
      postSummaryGraceMs: 400,
      killEscalationMs: 300,
      bunArgs: [],
    });
    const res = suite.results[0]!;
    expect(res.timedOut).toBe(true);
    expect(res.hungAfterReport).toBe(true);
    expect(fileFailed(res)).toBe(true);
    expect(res.elapsedMs).toBeLessThan(10_000);
    expect(res.diagnostics).not.toBeNull();
    expect(res.diagnostics).toContain("processes:");
    expect(res.diagnostics).toContain("sleep");
    expect(res.diagnostics).toContain("handles:");
    expect(fs.existsSync(pidFile)).toBe(true);
    const childPid = Number(fs.readFileSync(pidFile, "utf8").trim());
    expect(childPid).toBeGreaterThan(0);
    expect(await until(() => !alive(childPid), 3_000)).toBe(true);
  }, 30_000);

  test("destroying tracked server sockets lets server.close settle immediately even with an active peer", async () => {
    const sockets = new Set<net.Socket>();
    const server = net.createServer((socket) => {
      sockets.add(socket);
      socket.on("close", () => sockets.delete(socket));
      socket.on("error", () => {});
    });
    await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
    const port = (server.address() as net.AddressInfo).port;
    const client = net.connect(port, "127.0.0.1");
    client.on("error", () => {});
    cleanups.push(() => client.destroy());
    await new Promise<void>((resolve) => client.once("connect", resolve));
    expect(await until(() => sockets.size === 1, 2_000)).toBe(true);
    const started = performance.now();
    for (const socket of sockets) socket.destroy();
    sockets.clear();
    await new Promise<void>((resolve) => server.close(() => resolve()));
    expect(performance.now() - started).toBeLessThan(1_000);
  });

  test("does not hang after a worker exits when a detached grandchild holds stdout open", async () => {
    const dir = makeScratch("ardia-tr-pipe-");
    const pidFile = path.join(dir, "grandchild.pid");
    cleanups.push(() => {
      try {
        const pid = Number(fs.readFileSync(pidFile, "utf8").trim());
        if (pid > 0 && alive(pid)) process.kill(pid, "SIGKILL");
      } catch {}
    });
    fs.writeFileSync(
      path.join(dir, "leak-fd.test.ts"),
      [
        'import { expect, test } from "bun:test";',
        'import { spawn } from "node:child_process";',
        'import fs from "node:fs";',
        'test("spawns a detached grandchild inheriting stdout", () => {',
        '  const child = spawn("/bin/sleep", ["60"], { detached: true, stdio: ["ignore", "inherit", "ignore"] });',
        `  fs.writeFileSync(${JSON.stringify(pidFile)}, String(child.pid));`,
        "  child.unref();",
        "  expect(child.pid).toBeGreaterThan(0);",
        "});",
        "",
      ].join("\n"),
    );

    const suite = await runSuite(["leak-fd.test.ts"], {
      cwd: dir,
      jobs: 1,
      fileTimeoutMs: 10_000,
      postExitDrainMs: 250,
      bunArgs: [],
    });
    const res = suite.results[0]!;
    expect(fileFailed(res)).toBe(false);
    expect(res.drainedAfterExit).toBe(true);
    expect(res.elapsedMs).toBeLessThan(5_000);
  }, 30_000);
});
