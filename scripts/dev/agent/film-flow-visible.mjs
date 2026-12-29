import { execFileSync, spawn } from "node:child_process";
import { closeSync, existsSync, mkdtempSync, openSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { forBuild, launchVariables, scratchInstance, testCopyLaunch } from "../../lib/launchEnv.mjs";
import { exited, screenPainted, stop, whenPrinted } from "./film-flow-linux.mjs";
import { onHostedRunner } from "./film-flow-windows.mjs";

const ROOT = fileURLToPath(new URL("../../../", import.meta.url));
export const IN_LOCK = "--in-lock";
export const VISIBLE_FPS = 60;
const LEAD_MS = 10_000;
const RPC_MS = 1000;
const TAIL_MS = 15_000;
const SAMPLE = { width: 180, height: 120 };

export const underPointerLock = (program, args, wait = 300) => [join(ROOT, "scripts/dev/agent/locked"), ["pointer", "--wait", String(wait), "--", process.execPath, program, ...args, IN_LOCK]];

export const holdsPointer = (env = process.env) => (env.AC_LOCKED_HELD ?? "").split("\n").some((held) => held.endsWith("/ac-pointer.lockf"));

export function whyNotVisible({ platform = process.platform, env = process.env } = {}) {
  if (platform === "darwin" && onHostedRunner(env)) return null;
  return "this takes over the screen, mouse and keyboard, so it runs only on GitHub's own Macs: scripts/dev/agent/run --ci --runner macos-26";
}

export function launchOf(binary, data) {
  const { env, args } = testCopyLaunch(
    { ARDIA_DATA_DIR: data, ...launchVariables({ instance: scratchInstance(data) }) },
    { args: ["--no-onboarding", "--use-mock-keychain", "--data-dir", data] },
  );
  return { env: forBuild(binary, env), args };
}

export function markerFrames(rgb) {
  return Array.from({ length: Math.floor(rgb.length / 3) }, (_, at) => rgb[at * 3] > 150 && rgb[at * 3 + 1] < 110 && rgb[at * 3 + 2] > 150);
}

export function visibleEnvironment(env, base = process.env) {
  const merged = { ...base, ...env };
  for (const name of ["ARDIA_BACKGROUND", "ARDIA_FRAME_TAP"]) delete merged[name];
  return merged;
}

export const recordingSeconds = (actions) =>
  Math.ceil((LEAD_MS + TAIL_MS + actions.reduce((sum, action) => sum + (action.type === "wait" ? action.ms : RPC_MS), 0)) / 1000);

export function filmedPart({ corner, seconds, goneMs, endMs }) {
  if (!corner[0]) throw new Error("the recording started after the marker was gone, so its start is unknown");
  const gone = corner.indexOf(false);
  if (gone < 0) throw new Error("the marker never left the recording");
  const startMs = Math.round(goneMs - (gone / VISIBLE_FPS) * 1000);
  const from = gone / VISIBLE_FPS;
  const length = (endMs - startMs) / 1000 - from;
  if (from + length > seconds) throw new Error(`the recording ended after ${seconds.toFixed(1)} s, before the scenario did`);
  return { from, length, firstFrameMs: goneMs };
}

const largest = (windows) => [...windows].sort((a, b) => b.width * b.height - a.width * a.height)[0];

export function windowToShow(windowKind, atStart, atEnd) {
  if (windowKind === "main") return largest(atStart);
  const before = new Set(atStart.map(({ id }) => id));
  const opened = largest(atEnd.filter(({ id }) => !before.has(id)));
  if (!opened) throw new Error(`the scenario is about the ${windowKind} window, but no new window was open at its end`);
  return opened;
}

export async function endsWithin(child, ms, what) {
  if (exited(child)) return;
  let timer;
  const late = new Promise((done) => { timer = setTimeout(done, ms, true); });
  const ended = new Promise((done, fail) => child.once("exit", () => done(false)).once("error", (error) => fail(new Error(`${what} didn't start: ${error.message}`))));
  if (!(await Promise.race([ended, late]).finally(() => clearTimeout(timer)))) return;
  await stop(child, "SIGKILL");
  throw new Error(`${what} didn't end within ${Math.round(ms / 1000)} s`);
}

export function cropTo(main, screen) {
  const scale = screen.pixels / screen.points;
  const even = (value) => Math.floor((value * scale) / 2) * 2;
  return `crop=${even(main.width)}:${even(main.height)}:${even(Math.max(0, main.x))}:${even(Math.max(0, main.y))}`;
}

const run = (command, args, options = {}) => execFileSync(command, args.map(String), { encoding: "utf8", timeout: 180_000, maxBuffer: 1 << 28, stdio: ["ignore", "pipe", "pipe"], ...options });
const pause = (ms) => new Promise((done) => setTimeout(done, ms));
const about = (before, after) => before.length === after.length && before.reduce((count, value, at) => count + (Math.abs(value - after[at]) > 12), 0) < 8;

const READY = /^retina \d+x\d+ display (\d+)$/m;

export async function startRetinaScreen(program, args = [], timeoutMs = 45_000) {
  const child = spawn(program, args, { stdio: ["pipe", "pipe", "ignore"] });
  const said = await whenPrinted(child, child.stdout, READY, "The 2x screen", timeoutMs).catch(async (error) => {
    await stop(child, "SIGKILL");
    throw error;
  });
  for (const handle of [child, child.stdin, child.stdout]) handle.unref();
  return { child, program, args, display: READY.exec(said)[1] };
}

export function checkRetinaScreen({ child }) {
  if (exited(child)) throw new Error(`the 2x screen ended during the film (${child.signalCode ?? child.exitCode}), so the two sides don't match`);
}

export async function endRetinaScreen({ child, program, args, display }, timeoutMs = 20_000) {
  child.stdin.destroy();
  await endsWithin(child, timeoutMs, "The 2x screen");
  const look = spawn(program, [...args, display], { stdio: "ignore" });
  await endsWithin(look, timeoutMs, "The look for the 2x screen");
  if (look.exitCode !== 0) throw new Error("macOS still has the 2x screen");
}

function refuse(env) {
  const why = whyNotVisible({ env });
  if (why) throw new Error(why);
  if (!holdsPointer(env)) throw new Error("a visible film needs scripts/dev/agent/locked pointer: start scripts/dev/agent/film-flow --visible, which takes it");
}

export function visibleDeps(actions, host = process.env, { retina = false } = {}) {
  const recordings = new Map();
  let desk = null;
  let screen = null;
  const windowsOf = ({ app }) => JSON.parse(run(desk, ["windows", app.pid]));
  const grab = (tapDir) => {
    const picture = join(tapDir, "look.png");
    run("screencapture", ["-x", "-D", "1", picture]);
    return run("ffmpeg", ["-v", "error", "-i", picture, "-vf", `scale=${SAMPLE.width}:${SAMPLE.height}:flags=area,format=gray`, "-f", "rawvideo", "-"], { encoding: "buffer" });
  };
  return {
    async launchApp({ appCopy, env, logPath, windowKind }) {
      refuse(host);
      if (run("ioreg", ["-n", "Root", "-d1"]).includes("CGSSessionScreenIsLocked")) throw new Error("the screen is locked, so nothing can be filmed");
      if (!desk) {
        desk = join(mkdtempSync(join(process.env.RUNNER_TEMP ?? tmpdir(), "film-flow-desk-")), "desk");
        const build = (program, source) => run("clang++", ["-std=c++20", "-fobjc-arc", "-O1", "-o", program, join(ROOT, "scripts/dev/agent", source), "-framework", "AppKit", "-framework", "QuartzCore"]);
        build(desk, "film-mac-quit.mm");
        if (retina) {
          const program = join(dirname(desk), "retina");
          build(program, "film-flow-retina.mm");
          screen = await startRetinaScreen(program);
        }
      }
      if (screen) checkRetinaScreen(screen);
      const binary = join(appCopy, "Contents/MacOS", run("plutil", ["-extract", "CFBundleExecutable", "raw", join(appCopy, "Contents/Info.plist")]).trim());
      const launch = launchOf(binary, env.ARDIA_DATA_DIR);
      const log = openSync(logPath, "w");
      const app = spawn(binary, launch.args, { stdio: ["ignore", log, log], env: visibleEnvironment({ ...env, ...launch.env }) });
      closeSync(log);
      recordings.set(env.ARDIA_FRAME_TAP, { app, windowKind });
    },
    async waitUntilDrawn(tapDir, deadlineMs) {
      const recording = recordings.get(tapDir);
      const windows = () => windowsOf(recording);
      let previous = null;
      for (let still = 0; still < 3; ) {
        if (Date.now() >= deadlineMs) throw new Error("Ardia's window never came to rest in front");
        const main = largest(windows());
        const inFront = main && JSON.parse(run(desk, ["front"])).pid === recording.app.pid;
        if (main && !inFront) run(desk, ["write", main.x + 95, main.y + main.height - 90, ""]);
        const shown = inFront ? grab(tapDir) : null;
        still = shown && previous && screenPainted(shown) && about(previous, shown) ? still + 1 : 0;
        previous = shown;
        await pause(200);
      }
      recording.windows = windows();
      recording.marker = spawn(desk, ["marker"], { stdio: ["pipe", "pipe", "ignore"] });
      await whenPrinted(recording.marker, recording.marker.stdout, /shown/, "The marker");
      recording.movie = join(tapDir, "screen.mov");
      recording.recorder = spawn("screencapture", ["-v", "-x", "-D", "1", "-V", String(recordingSeconds(actions)), recording.movie], { stdio: "ignore" });
      await pause(LEAD_MS);
      const gone = whenPrinted(recording.marker, recording.marker.stdout, /gone/, "The marker's end");
      recording.marker.stdin.end();
      await gone;
      recording.goneMs = Date.now();
    },
    async stopFilming(tapDir) {
      const recording = recordings.get(tapDir);
      recording.endMs = Date.now();
      recording.windowsAtEnd = windowsOf(recording);
    },
    async pickTapVideo(tapDir) {
      const { recorder, movie, goneMs, endMs, windows, windowsAtEnd, windowKind } = recordings.get(tapDir);
      await endsWithin(recorder, (recordingSeconds(actions) + 30) * 1000, "screencapture");
      if (screen) checkRetinaScreen(screen);
      if (!existsSync(movie)) throw new Error("screencapture wrote no film");
      const corner = run("ffmpeg", ["-v", "error", "-i", movie, "-vf", `fps=${VISIBLE_FPS},crop=16:16:iw-24:ih-24,scale=1:1:flags=area`, "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], { encoding: "buffer" });
      const [pixels, seconds] = run("ffprobe", ["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,duration", "-of", "csv=p=0", movie]).trim().split(",").map(Number);
      const { from, length, firstFrameMs } = filmedPart({ corner: markerFrames(corner), seconds, goneMs, endMs });
      const points = Number(run("osascript", ["-l", "JavaScript", "-e", 'ObjC.import("AppKit"); $.NSScreen.screens.js[0].frame.size.width']));
      const video = join(tapDir, "window-0-0.mp4");
      const crop = cropTo(windowToShow(windowKind, windows, windowsAtEnd), { pixels, points });
      run("ffmpeg", ["-v", "error", "-y", "-i", movie, "-vf", `fps=${VISIBLE_FPS},trim=start=${from.toFixed(3)}:duration=${length.toFixed(3)},setpts=PTS-STARTPTS,${crop}`, "-an", "-c:v", "libx264", "-preset", "fast", "-crf", "12", "-pix_fmt", "yuv420p", video]);
      writeFileSync(join(tapDir, "window-0-0.frames.txt"), `0.000 slot 0 dropped 0 capture_unix_ms ${firstFrameMs}\n`);
      return video;
    },
    async finishRecording(tapDir) {
      const recording = recordings.get(tapDir);
      recordings.delete(tapDir);
      for (const child of [recording?.marker, recording?.recorder]) if (child) await stop(child, "SIGKILL");
    },
    async closeScreen() {
      const open = screen;
      screen = null;
      if (open) await endRetinaScreen(open);
    },
    prefersReducedMotion: () => true,
  };
}
