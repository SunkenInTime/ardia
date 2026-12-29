import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

export const SCREEN = Object.freeze({ width: 1440, height: 960 });
export const FILMED = Object.freeze({ x: 80, y: 80, width: 1280, height: 800 });
const RECORD_FPS = 30;
const PAINTED_RANGE = 24;
const STILL_GRABS = 3;
const LAUNCHER = "bin/ardia";
const GPUI_APP = "lib/ardia/libardia_app.so";
const X11_WINDOWS = fileURLToPath(new URL("../../build/linux/x11_windows.py", import.meta.url));
const USER_NAMESPACES = "/proc/sys/kernel/apparmor_restrict_unprivileged_userns";

export const isLinuxPackage = (path) => path.endsWith(".tar.xz") || existsSync(join(path, LAUNCHER));

export function recordingStartMs(log) {
  const match = /\bstart: (\d+\.\d+)/.exec(log);
  return match ? Math.round(Number(match[1]) * 1000) : null;
}

export const takesMonitorSize = (help) => /^-crtcs\b/m.test(help);

export function screenArgs(help = "") {
  const size = `${SCREEN.width}x${SCREEN.height}`;
  return ["-displayfd", "1", "-screen", "0", `${size}x24`, ...(takesMonitorSize(help) ? ["-crtcs", `1@${size}`] : []), "-nolisten", "tcp", "-wr"];
}

function xvfbHelp() {
  const run = spawnSync("Xvfb", ["-help"], { encoding: "utf8", timeout: 10_000 });
  return `${run.stdout ?? ""}\n${run.stderr ?? ""}`;
}

const filmedArea = (display) => ["-video_size", `${FILMED.width}x${FILMED.height}`, "-i", `${display}+${FILMED.x},${FILMED.y}`];

export function recorderArgs({ display, videoPath }) {
  return [
    "-hide_banner", "-y", "-f", "x11grab", "-draw_mouse", "0", "-framerate", String(RECORD_FPS),
    ...filmedArea(display),
    "-c:v", "libx264", "-preset", "ultrafast", "-crf", "14", "-pix_fmt", "yuv420p", videoPath,
  ];
}

export function pressAsLinux(params) {
  if (!Array.isArray(params?.actions)) return params;
  const actions = params.actions.map((action) =>
    action.type === "key" && action.key?.includes("cmd-") ? { ...action, key: action.key.replaceAll("ctrl-", "super-").replaceAll("cmd-", "ctrl-") } : action);
  return { ...params, actions };
}

function withoutNative(params) {
  if (!Array.isArray(params?.actions)) return params;
  return { ...params, actions: params.actions.map(({ native, ...action }) => action) };
}

export function screenPainted(grey) {
  let low = 255;
  let high = 0;
  for (const value of grey) {
    low = Math.min(low, value);
    high = Math.max(high, value);
  }
  return high - low >= PAINTED_RANGE;
}

function grabScreen(display) {
  const run = spawnSync("ffmpeg", [
    "-v", "error", "-f", "x11grab", "-draw_mouse", "0", ...filmedArea(display),
    "-frames:v", "1", "-vf", "scale=180:120:flags=area,format=gray", "-f", "rawvideo", "-",
  ], { timeout: 10_000, maxBuffer: 1 << 20 });
  return run.status === 0 ? run.stdout : Buffer.alloc(0);
}

export function windowsOn(display) {
  const run = spawnSync("python3", ["-I", X11_WINDOWS, "--display", display], { encoding: "utf8", timeout: 10_000 });
  if (run.status !== 0) throw new Error(`film-flow couldn't check where Ardia's windows are: ${run.error?.message ?? run.stderr.trim()}`);
  return JSON.parse(run.stdout);
}

export function placementProblem(windows, filmed = FILMED) {
  const placed = windows.filter((window) => !window.placesItself);
  if (!placed.length) return "the screen shows no window";
  const named = ({ name, width, height, x, y }) => `"${name}" (${width}x${height} at ${x},${y})`;
  const problems = [];
  for (const [index, window] of placed.entries()) {
    const past = Object.entries({
      left: filmed.x - window.x, top: filmed.y - window.y,
      right: window.x + window.width - filmed.x - filmed.width, bottom: window.y + window.height - filmed.y - filmed.height,
    }).filter(([, pixels]) => pixels > 0).map(([edge, pixels]) => `${pixels} px past the ${edge} edge`);
    if (past.length) problems.push(`${named(window)} reaches ${past.join(" and ")}`);
    for (const other of placed.slice(index + 1)) {
      const width = Math.min(window.x + window.width, other.x + other.width) - Math.max(window.x, other.x);
      const height = Math.min(window.y + window.height, other.y + other.height) - Math.max(window.y, other.y);
      if (width > 0 && height > 0) problems.push(`${named(other)} covers ${width}x${height} px of ${named(window)}`);
    }
  }
  return problems.length ? problems.join("; ") : null;
}

export function linuxEnvironment(env, display, base = process.env) {
  const home = join(env.ARDIA_DATA_DIR, "home");
  const folders = { HOME: home, XDG_CONFIG_HOME: join(home, ".config"), XDG_DATA_HOME: join(home, ".local/share"), XDG_CACHE_HOME: join(home, ".cache"), XDG_STATE_HOME: join(home, ".local/state") };
  const merged = { ...base, ...env, ...folders, ARDIA_BACKGROUND: "1", DISPLAY: display, XDG_SESSION_TYPE: "x11" };
  for (const name of ["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "ARDIA_FRAME_TAP"]) delete merged[name];
  return merged;
}

const restrictsUserNamespaces = () => existsSync(USER_NAMESPACES) && readFileSync(USER_NAMESPACES, "utf8").trim() === "1";
export const exited = (child) => child.exitCode !== null || child.signalCode !== null;

export function whenPrinted(child, stream, pattern, what, timeoutMs = 15_000) {
  return new Promise((resolve, reject) => {
    let text = "";
    const timer = setTimeout(() => reject(new Error(`${what} wasn't ready after ${timeoutMs / 1000} s: ${text.slice(-400)}`)), timeoutMs);
    const read = (chunk) => {
      text += chunk;
      if (pattern.test(text)) settle(resolve, text);
    };
    const failed = (error) => settle(reject, new Error(`${what} didn't start: ${error.message}`));
    const left = (code) => settle(reject, new Error(`${what} exited ${code}: ${text.slice(-400)}`));
    const settle = (finish, value) => {
      clearTimeout(timer);
      stream.off("data", read);
      child.off("error", failed).off("exit", left);
      finish(value);
    };
    stream.setEncoding("utf8").on("data", read);
    child.once("error", failed).once("exit", left);
  });
}

export async function stop(child, signal, timeoutMs = 10_000) {
  if (exited(child)) return;
  const gone = new Promise((resolve) => child.once("exit", resolve));
  child.kill(signal);
  const timer = setTimeout(() => child.kill("SIGKILL"), timeoutMs);
  await gone;
  clearTimeout(timer);
}

const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

export async function untilPlaced(display, deadlineMs, { grab = grabScreen, listed = windowsOn, now = Date.now, wait = pause } = {}) {
  let previous = null;
  for (let still = 0; still < STILL_GRABS && now() < deadlineMs; ) {
    const shown = grab(display);
    still = previous && screenPainted(shown) && shown.equals(previous) ? still + 1 : 0;
    previous = shown;
    if (still < STILL_GRABS) await wait(150);
  }
  if (!previous || !screenPainted(previous)) throw new Error("Ardia's window never painted on the private screen");
  const problem = placementProblem(listed(display));
  if (problem) throw new Error(`the film of ${FILMED.width}x${FILMED.height} at ${FILMED.x},${FILMED.y} would hide part of Ardia: ${problem}`);
}

export function linuxDeps() {
  const recordings = new Map();
  return {
    asPressed: (params) => withoutNative(pressAsLinux(params)),
    appVersion: () => {
      throw new Error("this scenario marks release notes as seen, which a Linux package can't be asked for yet");
    },
    prepareAppCopy(source, copyDir) {
      mkdirSync(copyDir, { recursive: true });
      const [command, args] = source.endsWith(".tar.xz") ? ["tar", ["-xJf", source, "-C", copyDir]] : ["cp", ["-a", source, copyDir]];
      const run = spawnSync(command, args, { encoding: "utf8", timeout: 180_000 });
      if (run.status !== 0) throw new Error(`${command} couldn't copy ${source}: ${run.error?.message ?? run.stderr.trim()}`);
      const root = readdirSync(copyDir).map((name) => join(copyDir, name)).find((path) => existsSync(join(path, LAUNCHER)));
      if (!root) throw new Error(`${source} holds no ${LAUNCHER}`);
      if (!existsSync(join(root, GPUI_APP))) {
        throw new Error(`${source} has no ${GPUI_APP}: a build this old ignores ARDIA_DATA_DIR and opens the real profile, so film-flow won't start it`);
      }
      return root;
    },
    listPids(root) {
      const run = spawnSync("pgrep", ["-f", `${root}/`], { encoding: "utf8", timeout: 10_000 });
      return (run.stdout ?? "").split(/\s+/).filter(Boolean).map(Number);
    },
    async launchApp({ appCopy, env, logPath }) {
      const tapDir = env.ARDIA_FRAME_TAP;
      const recording = { children: [], display: null, recorder: null };
      recordings.set(tapDir, recording);
      const xvfb = spawn("Xvfb", screenArgs(xvfbHelp()), { stdio: ["ignore", "pipe", "ignore"] });
      recording.children.push([xvfb, "SIGTERM"]);
      const display = `:${(await whenPrinted(xvfb, xvfb.stdout, /^\d+\n/, "Xvfb")).trim()}`;
      recording.display = display;
      const videoPath = join(tapDir, "window-0-0.mp4");
      const ffmpeg = spawn("ffmpeg", recorderArgs({ display, videoPath }), { stdio: ["ignore", "ignore", "pipe"] });
      recording.children.unshift([ffmpeg, "SIGINT"]);
      recording.recorder = ffmpeg;
      const startMs = recordingStartMs(await whenPrinted(ffmpeg, ffmpeg.stderr, /\bstart: \d+\.\d+,/, "The screen recorder"));
      writeFileSync(join(tapDir, "window-0-0.frames.txt"), `0.000 slot 0 dropped 0 capture_unix_ms ${startMs}\n`);
      const flags = ["--no-onboarding", "--ozone-platform=x11", "--password-store=basic", ...(restrictsUserNamespaces() ? ["--no-sandbox"] : [])];
      const appEnv = linuxEnvironment(env, display);
      mkdirSync(appEnv.HOME, { recursive: true, mode: 0o700 });
      const app = spawn("sh", ["-c", 'log="$1"; shift; exec "$@" >"$log" 2>&1', "sh", logPath, join(appCopy, LAUNCHER), ...flags], {
        env: appEnv, detached: true, stdio: "ignore",
      });
      app.unref();
    },
    waitUntilDrawn: (tapDir, deadlineMs) => untilPlaced(recordings.get(tapDir).display, deadlineMs),
    async stopFilming(tapDir) {
      await stop(recordings.get(tapDir).recorder, "SIGINT");
    },
    async finishRecording(tapDir) {
      const recording = recordings.get(tapDir);
      recordings.delete(tapDir);
      for (const [child, signal] of recording?.children ?? []) await stop(child, signal);
    },
    pickTapVideo: (tapDir) => join(tapDir, "window-0-0.mp4"),
    prefersReducedMotion: () => true,
    forgetLaunchServices: () => ({ status: 0 }),
    markAppCopyForgotten: () => {},
  };
}
