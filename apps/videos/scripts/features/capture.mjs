#!/usr/bin/env node
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { parseArgs } from "node:util";
import { connectControlSocket, CONTROL_PROTOCOL, MAX_DATA_DIR_BYTES, SOCKET_NAME } from "../../../../scripts/dev/agent/film-flow-lib.mjs";
import { INJECTION_ENTITLEMENTS, markAppCopyForgotten, prepareApp } from "../../../../scripts/lib/app-copy.mjs";
import { waitForStart } from "../../../../scripts/lib/control-start.mjs";
import { binaryOf, binaryPids, launch, sleep } from "../../../../scripts/lib/instance.mjs";
import { forgetApps } from "../../../../scripts/lib/launchservices.mjs";
import { overlay, pointer, timeline } from "./pointer.mjs";
import { servePages } from "./pages.mjs";
import { sceneFiles, sceneNames, validateScene } from "./seed.mjs";
import { peekCuts, verificationOptions, verify, verifyTiles } from "./verify.mjs";

const here = import.meta.dirname;
const defaultOut = resolve(here, "../../../site/public/feature-clips");
const run = (cmd, ...args) => execFileSync(cmd, args, { encoding: "utf8", timeout: 120000 });
const ff = (...args) => run("ffmpeg", "-nostdin", "-loglevel", "error", "-y", ...args);
const string = { type: "string" };
const boolean = { type: "boolean" };
const options = {
  app: string, recorder: string, cursor: string, scratch: string, out: string, manifest: string,
  from: string, limit: string, all: boolean, "skip-existing": boolean, "continue-on-error": boolean, help: boolean,
};

export function selectBatch(args, available = sceneNames()) {
  const { positionals, values } = parseArgs({ args, options, allowPositionals: true });
  if (values.help) return;
  if (values.all ? positionals.length : !positionals.length) throw new Error("Specify scene slugs or --all");
  const names = values.all ? [...available].sort() : positionals;
  for (const name of names) if (!available.includes(name)) throw new Error(`Unknown scene: ${name}`);
  const start = values.from === undefined ? 0 : names.indexOf(values.from);
  if (start < 0) throw new Error(`--from is outside the selection: ${values.from}`);
  const limit = values.limit === undefined ? Infinity : Number(values.limit);
  if (values.limit !== undefined && (!Number.isSafeInteger(limit) || limit < 1)) throw new Error("--limit requires a positive integer");
  const output = resolve(values.out ?? defaultOut);
  const pending = [], skipped = [];
  for (const slug of names.slice(start)) {
    if (pending.length >= limit) break;
    const [video, poster] = ["mp4", "webp"].map(ext => join(output, slug + "." + ext));
    if (values["skip-existing"]) {
      const mp4 = statSync(video, { throwIfNoEntry: false });
      const webp = statSync(poster, { throwIfNoEntry: false });
      if (mp4?.isFile() && webp?.isFile()) {
        skipped.push({ slug, status: "skipped", bytes: mp4.size, posterBytes: webp.size });
        continue;
      }
    }
    pending.push(slug);
  }
  return { values, pending, skipped, output };
}

function report(path, clips) {
  if (!path) return;
  mkdirSync(dirname(path), { recursive: true });
  const temp = path + "." + process.pid + ".tmp";
  writeFileSync(temp, JSON.stringify({ clips }, null, 2) + "\n");
  renameSync(temp, path);
}

export async function runBatch(batch, film, interrupted = () => false) {
  const { pending, skipped, values } = batch;
  const clips = [...skipped];
  for (const slug of pending) {
    if (interrupted()) throw new Error("Interrupted");
    console.log(`Filming ${slug}`);
    try {
      const result = await film(slug);
      clips.push({ slug, status: "pass", ...result });
    } catch (error) {
      clips.push({ slug, status: "fail", duration: null, bytes: null, posterBytes: null, ...error.clip, error: error.message });
      if (interrupted() || !values["continue-on-error"]) throw error;
      console.error(`${slug}: ${error.message}`);
    } finally {
      report(values.manifest, clips);
    }
  }
  return clips;
}

export function preflight(exec = run) {
  const check = (need, ...args) => {
    try { return exec(...args); }
    catch (error) { throw new Error(`Required: ${need}. ${error.message}`); }
  };
  const encoders = check("ffmpeg", "ffmpeg", "-hide_banner", "-encoders").split(/\s+/);
  for (const codec of ["libx264rgb", "libx264"]) {
    if (!encoders.includes(codec)) throw new Error(`Required: ffmpeg with ${codec} encoder`);
  }
  check("ffprobe", "ffprobe", "-version");
  check("Python 3 with Pillow and WebP support", "python3", "-c", "from PIL import Image, features; assert features.check('webp')");
}

function loadCursor(dir, root) {
  if (dir) copyFileSync(join(dir, "cursor-arrow.png"), join(root, "cursor-arrow.png"));
  const metadata = dir ? readFileSync(join(dir, "cursor.json"), "utf8") : run("swift", join(here, "../cursor.swift"), root);
  const { arrow } = JSON.parse(metadata);
  if (![arrow?.pt, arrow?.hot].every(pair => Array.isArray(pair) && pair.length === 2 && pair.every(Number.isFinite))) {
    throw new Error("Expected cursor.json with arrow.pt and arrow.hot");
  }
  return arrow;
}

async function record(recorder, pid, raw, scene, ctx, target) {
  const rec = spawn(recorder, [String(pid), raw, ...target], { stdio: ["ignore", "pipe", "inherit"] });
  const done = once(rec, "close");
  const lines = createInterface({ input: rec.stdout });
  const cuts = [[0, 0.13]];
  let start, end;
  try {
    for await (const line of lines) {
      console.log(line);
      if (line.startsWith("window ")) {
        [ctx.width, ctx.height] = line.slice(7).split(" ").map(Number);
      }
      if (!line.startsWith("recording ")) continue;
      start = Number(line.slice(10));
      const cut = async action => {
        const from = Date.now() - start;
        await action();
        cuts.push([from / 1000, (Date.now() - start) / 1000]);
      };
      await scene.act({ ...ctx, cut });
      end = Date.now();
      await sleep(300);
      break;
    }
  } finally {
    if (rec.exitCode === null) rec.kill("SIGTERM");
    const [code, signal] = await done;
    if (code !== 0 || !start) throw new Error(`ScreenCaptureKit failed (exit ${code ?? signal})`);
  }
  return { start, duration: (end - start) / 1000, events: ctx.events, cuts, width: ctx.width };
}

export function publishPair(srcDir, output, name, ops = { copyFileSync, renameSync, rmSync }) {
  mkdirSync(output, { recursive: true });
  const stage = mkdtempSync(join(output, ".clip-"));
  const files = [name + ".mp4", name + ".webp"];
  try {
    for (const file of files) ops.copyFileSync(join(srcDir, file), join(stage, file));
    const destMp4 = join(output, files[0]);
    const destWebp = join(output, files[1]);
    ops.renameSync(join(stage, files[0]), destMp4);
    try {
      ops.renameSync(join(stage, files[1]), destWebp);
    } catch (error) {
      ops.rmSync(destMp4, { force: true });
      throw error;
    }
  } finally {
    ops.rmSync(stage, { recursive: true, force: true });
  }
}

function encode(name, raw, take, scene, { arrow, root, output }) {
  const video = join(dirname(raw), name + ".mp4");
  const still = join(dirname(raw), name + ".webp");
  const png = join(dirname(raw), name + ".png");
  const checks = verificationOptions(name, scene);
  if (checks.tileCheck !== "skip") verifyTiles(raw, "", checks.tileCheck);
  if (checks.peekCuts) take.cuts.push(...peekCuts(raw));
  const keys = checks.tileCheck === "switch" ? verifyTiles(raw, `fps=30${timeline(take)},`, "switch") : [];
  const filters = take.events.length ? overlay(root, arrow, take, take.width) : ["-vf", `fps=30,scale=1120:-2:flags=lanczos${timeline(take)}`];
  if (scene.captureWindow) {
    filters[filters.length - 1] += ",scale=1120:700:force_original_aspect_ratio=decrease:force_divisible_by=2,pad=1120:700:(ow-iw)/2:(oh-ih)/2:0x212431,setsar=1";
  }
  ff("-i", raw, ...filters, "-t", String(take.duration), "-c:v", "libx264",
    ...(keys.length ? ["-force_key_frames", keys.map(frame => frame / 30).join(",")] : []),
    "-qp", "18", "-x264-params", "scenecut=0:bframes=0:weightp=0:ipratio=4",
    "-preset", "slow", "-pix_fmt", "yuv420p", "-movflags", "+faststart", "-an", video);
  ff("-ss", String(scene.poster), "-i", video, "-frames:v", "1", png);
  run("python3", "-c", "from PIL import Image; import sys; Image.open(sys.argv[1]).save(sys.argv[2], quality=93, method=6)", png, still);
  const result = {};
  try {
    verify(video, still, scene, result);
    publishPair(dirname(raw), output, name);
  } catch (error) {
    error.clip = result;
    throw error;
  }
  return result;
}

export async function targetWindow(scene, ctx, browser) {
  if (scene.captureWindow === "settings" || scene.captureWindow === "import") ctx.window = scene.captureWindow;
  if (scene.captureWindow === "little" && (!ctx.window || ctx.window === browser)) {
    throw new Error("Little Ardia setup must return its window id");
  }
  if (scene.captureWindow) {
    ctx.input = (...actions) => ctx.call("input", { window: ctx.window, actions });
    Object.assign(ctx, pointer(ctx.input));
    if (scene.captureWindow === "settings" || scene.captureWindow === "import") return [scene.captureWindow];
  }
  const { frame } = await ctx.call("windows.geometry", { window: ctx.window });
  if (scene.captureWindow === "little") {
    [, , ctx.width, ctx.height] = frame;
    return frame.map(String);
  }
  if (frame[2] !== ctx.width || frame[3] !== ctx.height) throw new Error(`Window resized to ${frame.slice(2)}`);
  return [];
}

export function launchOptions(scene, session, data, port) {
  const home = join(data, "home");
  return {
    data, onboarded: true, session,
    files: { "telemetry.json": { sharing: false, decidedAt: 1, askDoneAt: 1 }, ...sceneFiles(scene) },
    env: { ...scene.env, ...scene.extraEnv, ARDIA_FRAME_TAP: join(data, "frames"), HOME: home, CFFIXED_USER_HOME: home, ARDIA_TEST_INPUT: "1", ARDIA_BACKGROUND: "1" },
    args: ["--use-mock-keychain", "--disable-background-networking", `--host-resolver-rules=MAP *.example 127.0.0.1:${port}, MAP * ~NOTFOUND`, ...(scene.extraArgs ?? [])],
  };
}

async function capture({ app, port, recorder, interrupted }, scene, session, data, raw) {
  const opts = launchOptions(scene, session, data, port);
  mkdirSync(opts.env.HOME);
  for (const file of Object.keys(opts.files)) mkdirSync(dirname(join(data, file)), { recursive: true });
  const instance = await launch(app, opts);
  let socket;
  try {
    let id = 0;
    const call = (method, params) => {
      if (interrupted()) throw new Error("Interrupted");
      return socket.request(++id, method, params);
    };
    const path = join(data, SOCKET_NAME);
    const { status } = await waitForStart({
      connect: async () => existsSync(path) && (socket = await connectControlSocket(path)),
      request: call, protocol: CONTROL_PROTOCOL,
    });
    if (status.engine === "mock") throw new Error("Chromium did not load");
    const window = status.focusedWindow;
    const input = (...actions) => call("input", { window, actions });
    const first = session.windows[0];
    const [, , width, height] = first.frame;
    const sidebar = session.settings.sidebarWidth;
    const ctx = { call, sleep, window, input, width, height, sidebar, ...pointer(input) };
    let page;
    try {
      if (!scene.skipWaitPage) {
        const tab = session.tabs.find(t => t.id === first.activeTabIds[first.profileId]);
        page = await instance.page(t => t.url === tab.url && t.title === tab.title);
        for (const deadline = Date.now() + 8000; ; await sleep(100)) {
          if (await page.eval("document.readyState === 'complete' && document.body?.innerText.length > 0 && document.fonts.check('16px Allo')")) break;
          if (Date.now() >= deadline) throw new Error("Local page did not render");
        }
      }
      Object.assign(ctx, await scene.setup?.({ ...ctx, page, instance }));
    } finally {
      page?.close();
    }
    await sleep(1000);
    const target = await targetWindow(scene, ctx, window);
    return await record(recorder, instance.pid, raw, scene, ctx, target);
  } finally {
    socket?.close();
    await instance.quit();
  }
}

export async function withTake(root, name, action) {
  const data = mkdtempSync(join(root, "d-"));
  const raw = join(data, name + ".mov");
  try {
    return await action(data, raw);
  } finally {
    rmSync(raw, { force: true });
    rmSync(data, { recursive: true, force: true });
  }
}

async function film(name, context) {
  const { default: scene } = await import(`./scenes/${name}.mjs`);
  const session = validateScene(name, scene);
  verificationOptions(name, scene);
  return withTake(context.root, name, async (data, raw) => {
    const take = await capture(context, scene, session, data, raw);
    if (context.interrupted()) throw new Error("Interrupted");
    return encode(name, raw, take, scene, context);
  });
}

async function main({ values, output, pending, skipped }) {
  for (const { slug } of skipped) console.log(`Skipping ${slug}`);
  if (!pending.length) return report(values.manifest, skipped);
  preflight();
  const scratch = resolve(values.scratch ?? join(homedir(), "ardia-scratch/feature-clips"));
  mkdirSync(scratch, { recursive: true });
  const root = mkdtempSync(join(scratch, "run-"));
  const recorder = values.recorder ? resolve(values.recorder) : join(root, "feature-rec");
  const app = join(root, "copy/Ardia.app");
  let server, stopped = false;
  const interrupted = () => stopped;
  for (const signal of ["SIGTERM", "SIGINT", "SIGHUP"]) process.on(signal, () => { stopped = true; });
  try {
    if (Buffer.byteLength(join(root, "d-XXXXXX")) > MAX_DATA_DIR_BYTES) throw new Error(`Use a shorter --scratch path: ${scratch}`);
    if (!values.recorder) run("swiftc", join(here, "feature-rec.swift"), "-o", recorder);
    run(recorder, "--preflight");
    const arrow = loadCursor(values.cursor, root);
    server = await servePages();
    prepareApp(values.app ?? join(homedir(), "ardia-warm/main.app"), join(root, "copy"), { adhoc: true, entitlements: INJECTION_ENTITLEMENTS });
    const context = { root, output, app, recorder, arrow, port: server.address().port, interrupted };
    const clips = await runBatch({ pending, skipped, values }, name => film(name, context), interrupted);
    if (clips.some(clip => clip.status === "fail") || stopped) process.exitCode = 1;
  } finally {
    server?.close();
    if (existsSync(app)) {
      try {
        const binary = binaryOf(app);
        for (const pid of binaryPids(binary)) process.kill(pid, "SIGTERM");
        for (let i = 0; i < 30 && binaryPids(binary).size; i++) await sleep(100);
        if (binaryPids(binary).size) throw new Error(`Scratch app did not exit: ${app}`);
      } finally {
        if (!forgetApps([app]).includes(app)) throw new Error(`Could not unregister ${app}`);
        markAppCopyForgotten(app);
      }
    }
    rmSync(root, { recursive: true, force: true });
  }
}

if (import.meta.main) {
  let batch;
  try {
    batch = selectBatch(process.argv.slice(2));
    if (batch) await main(batch);
    else console.log(`Usage: node apps/videos/scripts/features/capture.mjs <slug>... | --all
  --from <slug>         Start at this scene (inclusive)
  --skip-existing       Skip complete MP4 and WebP pairs
  --limit <N>           Film at most N remaining scenes
  --continue-on-error   Keep filming after a failure and exit nonzero at the end
  --manifest <path>     Save JSON results after every clip
  --out <dir>           Default apps/site/public/feature-clips
  --app <build.app>     Default ~/ardia-warm/main.app
  --scratch <dir>       Default ~/ardia-scratch/feature-clips
  --recorder <path>     Precompiled feature-rec with --preflight (otherwise swiftc)
  --cursor <dir>        cursor-arrow.png and cursor.json from cursor.swift (otherwise swift)
Requires macOS with Screen Recording, ffmpeg with libx264rgb and libx264, ffprobe and Python 3 with Pillow.
Scenes: ${sceneNames().join(", ")}`);
  } catch (error) {
    console.error(error.message);
    process.exitCode = batch ? 1 : 2;
  }
}
