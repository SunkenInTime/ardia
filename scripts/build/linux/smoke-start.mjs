import { spawn } from "node:child_process";
import { realpathSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { stillStarting } from "../../lib/control-start.mjs";

export const FIRST_FRAME_LIMIT_MS = 30_000;
export const SLOW_START_MS = 5_000;
const ASK_EVERY_MS = 100;
const SHOWN_FRAMES = 15;

export class FirstFrameTimeout extends Error {}

const tick = (ms) => new Promise((settle) => setTimeout(settle, ms));
const seconds = (ms) => (ms / 1000).toFixed(1);

const mainWindowDrew = (health) => {
  if (!Array.isArray(health?.windows)) throw new Error(`debug.windows named no windows: ${JSON.stringify(health)}`);
  return health.windows.some((row) => row.category === "main" && row.first_frame_drawn === true);
};

export async function waitForFirstFrame({ request, launchedAt, alive = () => {}, onUnanswered = async () => {}, now = Date.now, wait = tick, limitMs = FIRST_FRAME_LIMIT_MS }) {
  const deadline = now() + limitMs;
  let unanswered = 0;
  for (;;) {
    alive();
    let reached = "its main window hasn't drawn yet";
    try {
      if (mainWindowDrew(await request("debug.windows", {}))) break;
    } catch (error) {
      if (!stillStarting(error)) throw error;
      unanswered += 1;
      reached = "debug.windows is still waiting for an answer";
      if (unanswered === 1) await onUnanswered();
    }
    if (now() >= deadline) throw new FirstFrameTimeout(`Ardia drew no first frame within ${seconds(limitMs)} s after its window opened (${reached})`);
    await wait(ASK_EVERY_MS);
  }
  const tookMs = now() - launchedAt;
  const lines = [`PASS  first frame -> drawn ${seconds(tookMs)} s after the launch`];
  if (tookMs > SLOW_START_MS) lines.push(`WARN  slow start: the first frame took ${seconds(tookMs)} s, over ${seconds(SLOW_START_MS)} s${unanswered ? `, and ${unanswered} request(s) got no answer meanwhile` : ""}`);
  return { tookMs, unanswered, lines };
}

export function mainProcess({ rootPid, rows, browser, procRoot = "/proc" }) {
  const wanted = realpathSync(browser);
  const family = new Set([rootPid]);
  for (let before = 0; before !== family.size; ) {
    before = family.size;
    for (const { pid, ppid } of rows) if (family.has(ppid)) family.add(pid);
  }
  const runsBrowser = ({ pid }) => {
    try {
      return realpathSync(join(procRoot, String(pid), "exe")) === wanted;
    } catch {
      return false;
    }
  };
  const running = rows.filter((row) => family.has(row.pid) && !row.zombie && runsBrowser(row));
  const pids = new Set(running.map(({ pid }) => pid));
  const topmost = running.filter(({ ppid }) => !pids.has(ppid));
  if (topmost.length !== 1) throw new Error(`${topmost.length} topmost processes run ${wanted} among this launch's ${family.size}, not 1`);
  return topmost[0].pid;
}

export const ranOutOfTime = (error, ...timeouts) => stillStarting(error) || error instanceof FirstFrameTimeout || timeouts.some((timeout) => error instanceof timeout);

export function stackCommands(pid, debuggerPath = "gdb") {
  const args = ["-q", "-batch", "-nx", "-iex", "set debuginfod enabled off", "-ex", "set pagination off", "-ex", "thread apply 1 bt 80", "-ex", "info sharedlibrary", "-p", String(pid)];
  return [["sudo", ["-n", debuggerPath, ...args]], [debuggerPath, args]];
}

function capture(command, args, limitMs) {
  return new Promise((settle) => {
    let text = "";
    const child = spawn(command, args, { stdio: ["ignore", "pipe", "pipe"] });
    const timer = setTimeout(() => child.kill("SIGKILL"), limitMs);
    for (const stream of [child.stdout, child.stderr]) {
      stream.setEncoding("utf8");
      stream.on("data", (chunk) => {
        text += chunk;
      });
    }
    const done = () => {
      clearTimeout(timer);
      settle(text);
    };
    child.on("error", (error) => {
      text += `${command}: ${error.message}\n`;
      done();
    });
    child.on("close", done);
  });
}

export const stackFrames = (text) => text.split(/\r?\n/).filter((line) => /^#\d+\s/.test(line));

export async function saveMainThreadStack({ findPid, file, outRoot, debuggerPath, limitMs = 60_000 }) {
  let text = "";
  try {
    for (const [command, args] of stackCommands(findPid(), debuggerPath)) {
      text += await capture(command, args, limitMs);
      if (stackFrames(text).length) break;
    }
    writeFileSync(join(outRoot, file), text, "utf8");
  } catch (error) {
    return [`INFO  the main thread's stack wasn't saved: ${error.message}`];
  }
  const frames = stackFrames(text);
  if (!frames.length) return [`INFO  the debugger found no stack of the main thread; its output is in ${file}`];
  return [`INFO  the main thread's stack (${file}):`, ...frames.slice(0, SHOWN_FRAMES).map((frame) => `INFO    ${frame.trim()}`)];
}
