import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { closeSync, cpSync, existsSync, mkdirSync, mkdtempSync, openSync, readFileSync, readSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import http from "node:http";
import { homedir } from "node:os";
import { basename, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  CONTROL_PROTOCOL, SOCKET_NAME, UsageError, assertSomethingMoves, buildConcatArgs, buildSessionSeed, buildSideBySideArgs, checkDataDir, connectControlSocket, inspectFootage, makeBadgePng,
} from "./film-flow-lib.mjs";
import { onHostedRunner } from "./film-flow-windows.mjs";
import { waitForStart } from "../lib/control-start.mjs";
import { forBuild, launchVariables, scratchInstance, testCopyLaunch } from "../lib/launchEnv.mjs";

const ROOT = fileURLToPath(new URL("../../", import.meta.url));
const FRAMEWORK = "Contents/Frameworks/Chromium Framework.framework";
const RELEASES = "https://github.com/ardia-browser/ardia/releases/download";
export const QUESTIONS = ["warning", "download", "page"];
export const QUITS = ["cli", "dock"];
export const KEYS = Object.freeze({ escape: 53, return: 36 });
export const SIDES = ["before", "after"];
export const FPS = 30;
export const LEAD_MS = 10_000;
export const SCHEDULE = Object.freeze({ quit: 1000, asked: 4000, back: 4500, behind: 6000, again: 6500, end: 9500, key: 9750, answered: 11_500 });
export const filmMs = (key) => (key ? 12_000 : 10_000);
export const recordSeconds = (key) => Math.ceil((LEAD_MS + filmMs(key)) / 1000) + 3;
export const IN_LOCK = "--in-lock";
const LATEST_MS = 400;
const LETTER = "Dear Ardia";
const OUTCOMES = { place: ["front", "behind"], answer: ["open", "cancelled", "quit"] };

export function parseArgs(argv) {
  const options = { cases: "warning:dock,download:dock,page:cli", engines: {}, expect: "" };
  const names = { "--before": "before", "--after": "after", "--out": "out", "--case": "cases", "--expect": "expect" };
  for (let at = 0; at < argv.length; at += 2) {
    const [flag, value] = [argv[at], argv[at + 1]];
    if (flag === "-h" || flag === "--help") return { help: true };
    const engine = /^--(before|after)-engine$/.exec(flag)?.[1];
    if (!engine && !Object.hasOwn(names, flag)) throw new UsageError(`${flag} isn't an option; see --help`);
    if (!value || value.startsWith("--")) throw new UsageError(`${flag} needs a value`);
    if (engine) options.engines[engine] = value;
    else options[names[flag]] = value;
  }
  for (const needed of ["before", "after", "out"]) if (!options[needed]) throw new UsageError(`--${needed} is missing; see --help`);
  options.cases = options.cases.split(",").map((one, at, all) => {
    const [question, quit, key, more] = one.split(":");
    if (!QUESTIONS.includes(question) || !QUITS.includes(quit) || (key !== undefined && !Object.hasOwn(KEYS, key)) || more !== undefined) {
      throw new UsageError(`${one} isn't a case: use ${QUESTIONS.join("|")}:${QUITS.join("|")}, and :${Object.keys(KEYS).join("|")} to press a key at the end`);
    }
    if (question === "warning" && quit === "cli") throw new UsageError(`${one} can't be filmed: \`ardia quit\` never shows the quit warning, so use warning:dock`);
    const round = all.slice(0, at + 1).filter((other) => other === one).length;
    return { question, quit, key, name: `${one.replaceAll(":", "-")}${round > 1 ? `-round-${round}` : ""}` };
  });
  options.expect = options.expect.split(",").filter(Boolean).map((one) => {
    const [side, wanted, more] = one.split("=");
    const about = Object.keys(OUTCOMES).find((name) => OUTCOMES[name].includes(wanted));
    if (!SIDES.includes(side) || !about || more !== undefined) throw new UsageError(`${one} isn't an expectation: use before or after with ${Object.values(OUTCOMES).flat().join("|")}, such as after=front`);
    if (about === "answer" && !options.cases.some(({ key }) => key)) throw new UsageError(`${one} needs a case that presses a key, such as page:cli:escape`);
    return { side, about, wanted };
  });
  return options;
}

export function engineNamed(wanted, table) {
  const rows = table.split("\n").filter((line) => /^[0-9a-f]{40}\t/.test(line)).map((line) => line.split("\t"));
  const found = /^[0-9a-f]{7,40}$/.test(wanted) ? rows.filter(([key]) => key.startsWith(wanted)) : [];
  if (found.length !== 1) throw new UsageError(`${wanted} names ${found.length} engines in prebuilt-engines.tsv; give one key, or the path of an ArdiaCore .tar.xz`);
  const [key, release, sha256, archive] = found[0];
  const tag = /^\d/.test(release) ? `v${release}` : release;
  return { key, sha256, url: `${RELEASES}/${tag}/ArdiaCore-${(archive || key).slice(0, 12)}.tar.xz` };
}

export function schedule({ now, wait }) {
  const began = now();
  return async (atMs) => {
    const left = atMs - (now() - began);
    if (left > 0) await wait(left);
    const late = Math.round(now() - began - atMs);
    if (late > LATEST_MS) throw new Error(`the step for ${atMs} ms came ${late} ms late, so the two sides wouldn't match: run it again`);
  };
}

export async function quitTwice({ at, quit, bringBack, look, press }) {
  await at(SCHEDULE.quit);
  const first = quit();
  await at(SCHEDULE.asked);
  const asked = look();
  await at(SCHEDULE.back);
  bringBack();
  await at(SCHEDULE.behind);
  const behind = look();
  await at(SCHEDULE.again);
  const second = quit();
  await at(SCHEDULE.end);
  const again = look();
  let pressed;
  if (press) {
    await at(SCHEDULE.key);
    press();
    await at(SCHEDULE.answered);
    pressed = look();
  }
  return { asked, behind, again, pressed, answers: await Promise.all([first, second]) };
}

export function verdict(start, { asked, behind, again, pressed, answers }) {
  const isQuestion = (window) => !start.windows.includes(window);
  const refused = answers.findIndex((answer) => answer !== true && answer?.quitting !== true);
  if (!asked.running) throw new Error("the first quit ended Ardia, so there was no question to film");
  if (refused >= 0) throw new Error(`the ${["first", "second"][refused]} quit wasn't accepted: ${JSON.stringify(answers[refused])}`);
  if (!asked.windows.some(isQuestion)) throw new Error(`the first quit opened no question: Ardia had ${start.windows.length} windows before it and ${asked.windows.length} after`);
  if (behind.front !== "other") throw new Error(`the other app didn't come back to the front: ${behind.front} was there`);
  if (!again.running) throw new Error("the second quit ended Ardia");
  if (!again.windows.some(isQuestion)) throw new Error("the question was gone after the second quit");
  const answer = pressed && (!pressed.running ? "quit" : pressed.windows.some(isQuestion) ? "open" : "cancelled");
  return { place: again.front === "ardia" && isQuestion(again.windows[0]) ? "front" : "behind", answer };
}

export async function writeInPage({ write, written, wait, tries = 5 }) {
  for (let turn = 1; turn <= tries; turn += 1) {
    write(LETTER);
    for (let look = 0; look < 20; look += 1) {
      if (written() === LETTER) return turn;
      await wait(100);
    }
  }
  throw new Error(`the page reported ${JSON.stringify(written())} instead of ${JSON.stringify(LETTER)} after ${tries} tries at typing`);
}

export function filmStart(corner, length) {
  if (!corner[0]) throw new Error("the recording started after the marker was gone, so its start is unknown");
  const start = corner.indexOf(false);
  if (start < 0) throw new Error("the marker never left the recording");
  const end = corner.indexOf(true, start);
  if (end < 0) throw new Error("the marker never came back, so the recording broke off");
  const seconds = (end - start) / FPS;
  if (seconds < length / 1000) throw new Error(`the marker came back after ${seconds.toFixed(1)} s, before the film was over`);
  return start / FPS;
}

export function markerFrames(rgb) {
  return Array.from({ length: Math.floor(rgb.length / 3) }, (_, at) => rgb[at * 3] > 150 && rgb[at * 3 + 1] < 110 && rgb[at * 3 + 2] > 150);
}

export function sideArgs({ movie, start, length, captions, out }) {
  const seconds = length / 1000;
  const graph = [`[0:v]fps=${FPS},trim=start=${start.toFixed(3)},setpts=PTS-STARTPTS,trim=duration=${seconds},scale=960:-2,setsar=1[v0]`];
  captions.forEach(({ from, to }, at) => graph.push(`[v${at}][${at + 1}:v]overlay=16:H-h-16:enable='between(t,${from / 1000},${to / 1000 - 0.001})'[v${at + 1}]`));
  const images = captions.flatMap(({ image }) => ["-i", image]);
  return ["-y", "-loglevel", "error", "-i", movie, ...images, "-filter_complex", graph.join(";"), "-map", `[v${captions.length}]`, "-an", "-c:v", "libx264", "-crf", "16", "-pix_fmt", "yuv420p", out];
}

export function surprises(films, expect) {
  return films.flatMap((film) => expect.filter(({ side, about, wanted }) => film.side === side && film[about] && film[about] !== wanted)
    .map(({ about, wanted }) => `${film.name} ${film.side}: expected ${wanted}, but it was ${film[about]}`));
}

export const underPointerLock = (program, args, wait = 300) => [join(ROOT, "scripts/agent/locked"), ["pointer", "--wait", String(wait), "--", process.execPath, program, ...args, IN_LOCK]];

export const holdsPointer = (env = process.env) => (env.AC_LOCKED_HELD ?? "").split("\n").some((held) => held.endsWith("/ac-pointer.lockf"));

export function assertHostedMac() {
  if (process.platform !== "darwin" || !onHostedRunner()) {
    throw new UsageError("this takes over the screen, mouse and keyboard, so it runs only on GitHub's own Macs: scripts/agent/run --ci --runner macos-26");
  }
}

export function launchOf(binary, data) {
  const { env, args } = testCopyLaunch(
    { ARDIA_DATA_DIR: data, ...launchVariables({ instance: scratchInstance(data) }) },
    { args: ["--no-onboarding", "--use-mock-keychain", "--data-dir", data] },
  );
  return { env: forBuild(binary, env), args };
}

const pause = (ms) => new Promise((done) => setTimeout(done, ms));
const run = (command, args, options = {}) => execFileSync(command, args.map(String), { encoding: "utf8", timeout: 180_000, maxBuffer: 1 << 28, stdio: ["ignore", "pipe", "pipe"], ...options });
const note = (...what) => console.log("film-mac-quit:", ...what);

async function until(what, probe, limit = 40_000) {
  const end = Date.now() + limit;
  let last = "not in time";
  while (Date.now() < end) {
    try {
      const got = await probe();
      if (got) return got;
    } catch (error) {
      last = error.message;
    }
    await pause(50);
  }
  throw new Error(`${what}: ${last}`);
}

export async function testSite() {
  const site = {};
  const reset = () => Object.assign(site, { ready: false, written: "", letters: 0, asked: 0 });
  reset();
  const ready = '<script>addEventListener("load",()=>fetch("/ready",{method:"POST"}))</script>';
  const page = `<!doctype html><title>A letter</title><style>body{font:20px sans-serif;margin:0}textarea{font:22px sans-serif;width:96vw;height:90vh}</style><textarea id=t autofocus></textarea><script>
let letters=0;t.onclick=()=>t.select();t.oninput=()=>fetch("/written/"+ ++letters,{method:"POST",body:t.value});
addEventListener("beforeunload",(event)=>{navigator.sendBeacon("/asked");event.preventDefault()})</script>${ready}`;
  const server = http.createServer((ask, reply) => {
    if (ask.url === "/slow.bin") {
      reply.writeHead(200, { "content-type": "application/octet-stream", "content-disposition": "attachment; filename=slow.bin", "content-length": 200 << 20 });
      const more = setInterval(() => reply.write(Buffer.alloc(65_536)), 100);
      return reply.on("close", () => clearInterval(more));
    }
    if (ask.method !== "POST") {
      reply.setHeader("content-type", "text/html");
      return reply.end(ask.url === "/letter" ? page : `<title>A page</title><h1>A page</h1>${ready}`);
    }
    const parts = [];
    ask.on("data", (part) => parts.push(part));
    return ask.on("end", () => {
      const letters = Number(/^\/written\/(\d+)$/.exec(ask.url)?.[1] ?? 0);
      if (letters > site.letters) Object.assign(site, { letters, written: Buffer.concat(parts).toString() });
      if (ask.url === "/ready") site.ready = true;
      if (ask.url === "/asked") site.asked += 1;
      reply.end();
    });
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  site.reset = reset;
  site.url = `http://127.0.0.1:${server.address().port}`;
  site.close = () => { server.closeAllConnections(); server.close(); };
  return site;
}

export function engineId(said) {
  const id = /^UUID: ([0-9A-F-]{36}) /m.exec(said)?.[1];
  if (!id) throw new Error(`no engine in this app: ${said.trim() || "dwarfdump found no UUID"}`);
  return id;
}

function sha256Of(path) {
  const [hash, part, file] = [createHash("sha256"), Buffer.alloc(1 << 22), openSync(path, "r")];
  for (let size = readSync(file, part); size > 0; size = readSync(file, part)) hash.update(part.subarray(0, size));
  closeSync(file);
  return hash.digest("hex");
}

export function unpackApp(given, dir) {
  const app = join(dir, "Ardia.app");
  if (/\.tar(\.zst)?$/.test(given)) run("tar", ["-xf", given, "-C", dir]);
  else if (given.endsWith(".zip")) run("ditto", ["-x", "-k", given, dir]);
  else run("ditto", [given, app]);
  if (!existsSync(join(app, "Contents/Info.plist"))) throw new UsageError(`${given} holds no Ardia.app`);
  return app;
}

function prepareApp(side, given, wanted, work) {
  const dir = join(work, side);
  mkdirSync(dir);
  const app = unpackApp(given, dir);
  const engine = () => engineId(run("xcrun", ["dwarfdump", "--uuid", join(app, FRAMEWORK, "Chromium Framework")]));
  const own = engine();
  if (!wanted) return { app, engine: own, from: "its own" };
  let archive = resolve(wanted);
  if (!existsSync(archive)) {
    const { key, sha256, url } = engineNamed(wanted, readFileSync(join(ROOT, "packages/ardiacore/prebuilt-engines.tsv"), "utf8"));
    archive = join(work, basename(url));
    if (!existsSync(archive)) run("curl", ["-fsSL", "--retry", 3, "--max-time", 170, "-o", archive, url]);
    if (sha256Of(archive) !== sha256) throw new Error(`the engine ${key} doesn't match its SHA-256 in prebuilt-engines.tsv`);
  }
  const unpacked = join(dir, "engine");
  mkdirSync(unpacked);
  run("tar", ["-xJf", archive, "-C", unpacked]);
  const framework = run("find", [unpacked, "-maxdepth", 6, "-type", "d", "-name", "Chromium Framework.framework"]).split("\n")[0];
  if (!framework) throw new Error(`${archive} holds no Chromium Framework.framework`);
  rmSync(join(app, FRAMEWORK), { recursive: true });
  run("ditto", [framework, join(app, FRAMEWORK)]);
  run("codesign", ["--force", "--deep", "--sign", "-", join(app, FRAMEWORK)]);
  run("codesign", ["--force", "--sign", "-", "--entitlements", join(ROOT, "crates/ardia-app/resources/Ardia.entitlements"), app]);
  run("codesign", ["--verify", "--deep", "--strict", app]);
  const now = engine();
  if (now === own) throw new Error(`--${side}-engine ${wanted} is the engine the app already had`);
  return { app, engine: now, from: basename(archive) };
}

async function filmOne({ side, app, question, quit, key, name, desk, site, work, out }) {
  const ask = (...args) => JSON.parse(run(desk, args));
  const data = checkDataDir(mkdtempSync(join(homedir(), ".fmq-")));
  const settings = { warnBeforeQuitting: question === "warning", cliControl: true };
  site.reset();
  const session = buildSessionSeed({ scenario: { route: `${site.url}/`, seed: { settings } }, mode: "light" });
  const seeds = { session, onboarding: { version: 1, completedAt: 1 }, telemetry: { sharing: false, installId: null, decidedAt: 1, askDoneAt: 1 } };
  for (const [file, content] of Object.entries(seeds)) writeFileSync(join(data, `${file}.json`), JSON.stringify(content));
  const log = openSync(join(out, `${side}-${name}.log`), "w");
  const binary = join(app, "Contents/MacOS", run("plutil", ["-extract", "CFBundleExecutable", "raw", join(app, "Contents/Info.plist")]).trim());
  const launch = launchOf(binary, data);
  const child = spawn(binary, launch.args, { stdio: ["ignore", log, log], env: { ...process.env, ...launch.env } });
  const running = () => child.exitCode === null && child.signalCode === null;
  const mine = [];
  let control;
  try {
    control = await until("Ardia's control socket", () => connectControlSocket(join(data, SOCKET_NAME)));
    let id = 0;
    const call = (method, params = {}, limit = 30_000) => control.request((id += 1), method, params, limit);
    await waitForStart({ request: call, protocol: CONTROL_PROTOCOL, alive: () => { if (!running()) throw new Error("Ardia ended while it was starting"); } });
    await until("Ardia's first page", () => site.ready && ask("windows", child.pid).length > 0, 90_000);
    let tries = 0;
    if (question === "download") {
      await call("new_tab", { url: `${site.url}/slow.bin` });
      await until("a running download", async () => JSON.stringify(await call("downloads.list")).includes("downloading"));
      await until("the download in the scratch folder", () => readdirSync(scratchInstance(data).downloadsDir).length > 0, 10_000);
    } else if (question === "page") {
      site.reset();
      await call("new_tab", { url: `${site.url}/letter` });
      await until("the page", () => site.ready);
      const [window] = ask("windows", child.pid).sort((a, b) => b.width * b.height - a.width * a.height);
      const [x, y] = [window.x + window.width * 0.6, window.y + window.height * 0.6];
      await until("Ardia in front", () => ask("front").pid === child.pid || (ask("write", x, y, "") && false), 10_000);
      tries = await writeInPage({ write: (text) => ask("write", x, y, text), written: () => site.written, wait: pause });
    }
    const paper = join(work, "note.txt");
    writeFileSync(paper, "Another app is in front of Ardia.\n");
    run("open", ["-F", "-e", paper]);
    const other = await until("TextEdit in front", () => { const front = ask("front"); return front.name === "TextEdit" && front; });
    mine.push(other.pid);
    await pause(1000);
    const look = () => {
      const { pid, name: front } = ask("front");
      return { front: pid === child.pid ? "ardia" : pid === other.pid ? "other" : front, windows: ask("windows", child.pid).map(({ id }) => id), running: running(), leaving: site.asked };
    };
    const start = look();
    const mark = async () => {
      const marker = spawn(desk, ["marker"], { stdio: ["pipe", "pipe", "inherit"] });
      mine.push(marker.pid);
      const said = (what) => new Promise((done) => marker.stdout.on("data", (data) => String(data).includes(what) && done(true)));
      const [shown, gone] = [said("shown"), said("gone")];
      await until("the marker", () => Promise.race([shown, pause(100)]), 10_000);
      return () => { marker.stdin.end(); return until("the marker's end", () => Promise.race([gone, pause(100)]), 5000); };
    };
    const unmark = await mark();
    const movie = join(work, `${side}-${name}.mov`);
    const recorder = spawn("screencapture", ["-v", "-x", "-V", String(recordSeconds(key)), movie], { stdio: "inherit" });
    mine.push(recorder.pid);
    await pause(LEAD_MS);
    await unmark();
    const at = schedule({ now: () => performance.now(), wait: pause });
    const seen = await quitTwice({
      at,
      quit: () => (quit === "dock" ? ask("quit", child.pid) : call("quit", {}, 4000).catch((error) => error.message)),
      bringBack: () => run("open", ["-a", "TextEdit"]),
      press: key && (() => ask("press", KEYS[key])),
      look,
    });
    await at(filmMs(key) + 100);
    await mark();
    await until("the end of the recording", () => recorder.exitCode !== null, 20_000);
    if (!existsSync(movie)) throw new Error("screencapture wrote no film");
    return { side, name, question, key, tries, start, ...seen, movie };
  } finally {
    control?.close();
    for (const pid of [child.pid, ...mine]) try { process.kill(pid, "SIGKILL"); } catch { continue; }
    await pause(500);
    rmSync(data, { recursive: true, force: true });
  }
}

function cut({ side, name, key, movie, work }) {
  const rgb = run("ffmpeg", ["-v", "error", "-i", movie, "-vf", `fps=${FPS},crop=16:16:iw-24:ih-24,scale=1:1:flags=area`, "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], { encoding: "buffer" });
  const length = filmMs(key);
  const steps = [["ANOTHER APP IN FRONT", 0, "quit"], ["QUIT", "quit", "back"], ["THE OTHER APP AGAIN", "back", "again"], ["QUIT A SECOND TIME", "again", key ? "key" : length], ...(key ? [[`${key} IS PRESSED`, "key", length]] : [])];
  const captions = steps.map(([text, from, to], at) => {
    const image = join(work, `caption-${at}.png`);
    writeFileSync(image, makeBadgePng(text, { scale: 3 }));
    return { image, from: SCHEDULE[from] ?? from, to: SCHEDULE[to] ?? to };
  });
  const [out, bare, start] = [join(work, `${side}-${name}.mp4`), join(work, `${side}-${name}-bare.mp4`), filmStart(markerFrames(rgb), length)];
  run("ffmpeg", sideArgs({ movie, start, length, captions: [], out: bare }));
  run("ffmpeg", sideArgs({ movie, start, length, captions, out }));
  return { out, footage: inspectFootage(bare, { side, fps: FPS }), lateMs: Math.round(LEAD_MS - start * 1000) };
}

export async function filmQuits({ before, after, out, cases, engines, expect }) {
  assertHostedMac();
  if (!holdsPointer()) throw new UsageError("this posts real clicks and keys, so it needs scripts/agent/locked pointer: start scripts/agent/film-mac-quit, which takes it");
  if (run("ioreg", ["-n", "Root", "-d1"]).includes("CGSSessionScreenIsLocked")) throw new Error("the screen is locked, so nothing can be filmed");
  if (run("ps", ["-axo", "comm="]).split("\n").some((command) => command.endsWith("/TextEdit"))) throw new Error("TextEdit is already open, and this would close it: quit it first");
  try {
    run("ffmpeg", ["-version"]);
  } catch {
    throw new Error("ffmpeg is missing: brew install ffmpeg");
  }
  mkdirSync(out, { recursive: true });
  const work = mkdtempSync(join(process.env.RUNNER_TEMP, "film-mac-quit-"));
  const desk = join(work, "desk");
  run("clang++", ["-std=c++20", "-fobjc-arc", "-O1", "-o", desk, join(ROOT, "scripts/agent/film-mac-quit.mm"), "-framework", "AppKit", "-framework", "QuartzCore"]);
  const apps = {};
  for (const [side, given] of [["before", before], ["after", after]]) {
    apps[side] = prepareApp(side, resolve(given), engines[side], work);
    note(`${side} has the engine ${apps[side].engine}, ${apps[side].from}`);
  }
  const rehearsal = join(work, "rehearsal.mov");
  run("screencapture", ["-v", "-x", "-V", 1, rehearsal], { timeout: 60_000 });
  if (!existsSync(rehearsal)) throw new Error("screencapture can't record this screen");
  const site = await testSite();
  const [films, clips] = [[], []];
  try {
    for (const one of cases) {
      const pair = {};
      for (const side of SIDES) {
        const film = await filmOne({ ...one, side, app: apps[side].app, desk, site, work, out });
        try {
          Object.assign(film, verdict(film.start, film));
          if (film.question === "page" && film.again.leaving !== 1) throw new Error(`the page was asked to leave ${film.again.leaving} times, not once`);
          pair[side] = cut({ ...film, work });
          film.lateMs = pair[side].lateMs;
        } catch (error) {
          cpSync(film.movie, join(out, basename(film.movie)));
          throw new Error(`${one.name} ${side}: ${error.message}; its recording is kept in ${out}`);
        }
        note(`${one.name} ${side}: the question is ${film.place === "front" ? "in front" : "behind the other app"} after the second quit${film.answer ? `, and ${{ open: "still open", cancelled: "cancelled", quit: "gone with Ardia" }[film.answer]} after ${film.key}` : ""}${film.tries ? ` (typed at try ${film.tries})` : ""}`);
        films.push({ ...film, movie: undefined });
      }
      assertSomethingMoves(pair.before.footage, pair.after.footage);
      const badges = SIDES.map((side) => { const path = join(work, `${side}.png`); writeFileSync(path, makeBadgePng(side, { scale: 3 })); return path; });
      const clip = join(work, `${one.name}.mp4`);
      run("ffmpeg", buildSideBySideArgs({ beforeVideo: pair.before.out, afterVideo: pair.after.out, beforeBadge: badges[0], afterBadge: badges[1], outPath: clip, fps: FPS }).args);
      clips.push(clip);
    }
  } finally {
    site.close();
    writeFileSync(join(out, "report.json"), JSON.stringify({ engines: Object.fromEntries(SIDES.map((side) => [side, apps[side].engine])), schedule: SCHEDULE, films }, null, 2));
  }
  const list = join(work, "clips.txt");
  writeFileSync(list, clips.map((clip) => `file '${clip}'\n`).join(""));
  const film = join(out, "film.mp4");
  run("ffmpeg", buildConcatArgs({ listFile: list, outPath: film }));
  let began = 0;
  const looks = cases.flatMap(({ key }) => {
    const shown = ["asked", "behind", "end", ...(key ? ["answered"] : [])].map((step) => `eq(n\\,${Math.round(((began + SCHEDULE[step]) / 1000) * FPS)})`);
    began += filmMs(key);
    return shown;
  });
  run("ffmpeg", ["-y", "-loglevel", "error", "-i", film, "-vf", `select='${looks.join("+")}',scale=960:-2,tile=4x${Math.ceil(looks.length / 4)}`, "-frames:v", "1", join(out, "sheet.png")]);
  const wrong = surprises(films, expect);
  for (const line of wrong) note(line);
  note(`${film} holds ${clips.length} films, ${began / 1000} seconds in all`);
  return wrong.length ? 1 : 0;
}
