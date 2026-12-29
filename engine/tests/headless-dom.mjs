import { spawn, spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";

export const QUIET_CHROME_FLAGS = [
  "--use-mock-keychain",
  "--disable-background-networking",
  "--disable-component-update",
  "--disable-sync",
  "--no-first-run",
  "--no-default-browser-check",
];

export function dumpEnd() {
  const token = randomBytes(12).toString("hex");
  const half = token.length / 2;
  return {
    script: `document.body.append(Object.assign(document.createElement("i"), { id: "dump-end-" + ${JSON.stringify(token.slice(0, half))} + ${JSON.stringify(token.slice(half))} }));`,
    marker: `<i id="dump-end-${token}"></i></body></html>`,
  };
}

const LIST_PROCESSES = "[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false); Get-CimInstance Win32_Process | Select-Object ProcessId, CommandLine | ConvertTo-Json -Compress";

export function windowsArgs(commandLine) {
  const args = [];
  let current = "";
  let started = false;
  let quoted = false;
  for (let i = 0; i < commandLine.length; i++) {
    const char = commandLine[i];
    if (char === "\\") {
      let slashes = 0;
      while (commandLine[i] === "\\") {
        slashes += 1;
        i += 1;
      }
      if (commandLine[i] === '"') {
        current += "\\".repeat(Math.floor(slashes / 2));
        if (slashes % 2) current += '"';
        else quoted = !quoted;
      } else {
        current += "\\".repeat(slashes);
        i -= 1;
      }
      started = true;
    } else if (char === '"') {
      quoted = !quoted;
      started = true;
    } else if (!quoted && (char === " " || char === "\t")) {
      if (started) args.push(current);
      current = "";
      started = false;
    } else {
      current += char;
      started = true;
    }
  }
  if (started) args.push(current);
  return args;
}

export function profileProcesses(rows, profile, exclude) {
  const flag = `--user-data-dir=${profile}`;
  return [rows].flat()
    .filter((row) => row && row.ProcessId !== exclude && typeof row.CommandLine === "string" && windowsArgs(row.CommandLine).includes(flag))
    .map((row) => row.ProcessId);
}

export function stopTree(child, { profile = null, windows = process.platform === "win32", run = spawnSync } = {}) {
  if (!child.pid) return;
  if (windows) {
    const killed = run("taskkill", ["/PID", String(child.pid), "/T", "/F"], { stdio: "ignore", windowsHide: true, timeout: 3_000 });
    if (killed.status !== 0 && profile) {
      const listed = run("powershell", ["-NoProfile", "-NonInteractive", "-Command", LIST_PROCESSES], {
        encoding: "utf8",
        windowsHide: true,
        timeout: 3_000,
      });
      let rows = [];
      try {
        rows = JSON.parse(listed.stdout || "[]");
      } catch {}
      for (const pid of profileProcesses(rows, profile, process.pid)) {
        run("taskkill", ["/PID", String(pid), "/F"], { stdio: "ignore", windowsHide: true, timeout: 3_000 });
      }
    }
    child.kill();
    return;
  }
  try {
    process.kill(-child.pid, "SIGKILL");
  } catch {
    child.kill("SIGKILL");
  }
}

export function dumpDom(chrome, args, { marker, profile = null, timeoutMs = 60_000, drainMs = 500, stopMs = 5_000, stop = stopTree, setTimer = setTimeout, clearTimer = clearTimeout }) {
  if (!marker) throw new Error("dumpDom needs the end marker the page writes last (see dumpEnd)");
  return new Promise((resolve, reject) => {
    const windows = process.platform === "win32";
    const child = spawn(chrome, args, { detached: !windows, windowsHide: true, stdio: ["ignore", "pipe", "pipe"] });
    let out = "";
    let err = "";
    let outcome = null;
    let closed = false;
    let exited = null;
    let windowsStopped = false;
    const timers = [];
    const later = (ms, run) => {
      const timer = setTimer(run, ms);
      timers.push(timer);
      return timer;
    };
    const stopChild = () => {
      if (windows && windowsStopped) return;
      windowsStopped = true;
      stop(child, { profile });
    };
    const settle = () => {
      if (!outcome || !closed) return;
      for (const timer of timers) clearTimer(timer);
      if (outcome.error) reject(outcome.error);
      else resolve(outcome.dom);
    };
    const failure = () => {
      const tail = err.trim().split("\n").slice(-3).join(" | ");
      return new Error(`${chrome} exited (code ${exited?.code ?? null}, signal ${exited?.signal ?? null}) before dumping a complete document${tail ? `: ${tail}` : ""}`);
    };
    const end = (result) => {
      if (outcome) return;
      outcome = result;
      stopChild();
      child.stdout.destroy();
      child.stderr.destroy();
      later(stopMs, () => {
        if (closed) return;
        closed = true;
        child.unref();
        outcome = { error: new Error(`${chrome} did not close within ${stopMs} ms of being stopped`) };
        settle();
      });
      settle();
    };
    const decide = () => {
      if (out.includes(marker)) end({ dom: out });
      else end({ error: failure() });
    };
    const deadline = later(timeoutMs, () => end({ error: new Error(`${chrome} dumped no complete document within ${timeoutMs} ms`) }));
    child.stdout.setEncoding("utf8");
    child.stderr.setEncoding("utf8");
    child.stdout.on("data", (chunk) => {
      out += chunk;
      if (out.includes(marker)) end({ dom: out });
    });
    child.stderr.on("data", (chunk) => {
      err = (err + chunk).slice(-4_000);
    });
    child.on("error", (error) => {
      if (!child.pid) closed = true;
      end({ error });
    });
    child.on("exit", (code, signal) => {
      exited = { code, signal };
      clearTimer(deadline);
      stopChild();
      if (!outcome) later(drainMs, () => outcome || decide());
    });
    child.on("close", (code, signal) => {
      exited ??= { code, signal };
      closed = true;
      if (!outcome) decide();
      settle();
    });
  });
}
