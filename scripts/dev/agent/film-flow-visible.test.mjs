import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { SCENARIOS, UsageError, assertHostedMac, buildPlan, checkScenarioFits, executePlan, inspectFootage, parseArgs } from "./film-flow-lib.mjs";
import { until } from "./kill-while-deleting-lib.mjs";
import { VISIBLE_FPS, checkRetinaScreen, cropTo, endRetinaScreen, endsWithin, filmedPart, recordingSeconds, startRetinaScreen, visibleDeps, visibleEnvironment, whyNotVisible, windowToShow } from "./film-flow-visible.mjs";

const script = fileURLToPath(new URL("./film-flow", import.meta.url));
const HOSTED = { GITHUB_ACTIONS: "true", RUNNER_ENVIRONMENT: "github-hosted" };

test("a visible film runs only on GitHub's own Macs", () => {
  assert.equal(whyNotVisible({ platform: "darwin", env: HOSTED }), null);
  for (const [platform, env] of [["darwin", {}], ["darwin", { CI: "true" }], ["darwin", { GITHUB_ACTIONS: "true" }], ["darwin", { ...HOSTED, RUNNER_ENVIRONMENT: "self-hosted" }], ["linux", HOSTED], ["win32", HOSTED]]) {
    assert.match(whyNotVisible({ platform, env }), /only on GitHub's own Macs/, `${platform} ${JSON.stringify(env)}`);
    assert.throws(() => assertHostedMac({ platform, env }), UsageError);
  }
});

test("on any other machine --visible ends before it copies, builds or opens anything", async (t) => {
  const dir = mkdtempSync(join(tmpdir(), "film-visible-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  mkdirSync(join(dir, "bin"));
  for (const tool of ["open", "screencapture", "osascript", "clang++", "codesign", "ditto", "ffmpeg"]) writeFileSync(join(dir, "bin", tool), `#!/bin/sh\necho ${tool} >> "${dir}/ran"\n`, { mode: 0o755 });
  const { GITHUB_ACTIONS: _ci, RUNNER_ENVIRONMENT: _runner, ...env } = process.env;
  for (const inLock of [[], ["--in-lock"]]) {
    const ran = spawnSync(process.execPath, [script, "--visible", "--scenario", "sidebar-grain", "--before", join(dir, "a.app"), "--after", join(dir, "b.app"), "--out", join(dir, "film.mp4"), ...inLock], { encoding: "utf8", env: { ...env, PATH: `${join(dir, "bin")}:${env.PATH}` } });
    assert.equal(ran.status, 64, ran.stderr);
    assert.match(ran.stderr, /only on GitHub's own Macs/);
  }
  const launch = (host) => visibleDeps([], host).launchApp({ appCopy: join(dir, "a.app"), env: {}, logPath: join(dir, "log"), windowKind: "main" });
  await assert.rejects(launch(env), /only on GitHub's own Macs/, "also for a caller that skips the command line");
  if (process.platform === "darwin") await assert.rejects(launch({ ...env, ...HOSTED, AC_LOCKED_HELD: "" }), /needs scripts\/dev\/agent\/locked pointer/);
  assert.equal(existsSync(join(dir, "ran")), false);
});

test("only a plan that asks for it films visibly, and what macOS draws can't be filmed hidden", { skip: process.platform === "win32" && "takes Mac apps" }, async () => {
  const grain = SCENARIOS["sidebar-grain"];
  assert.throws(() => checkScenarioFits(grain, "darwin"), /add --visible/);
  for (const [platform, visible] of [["darwin", true], ["linux", false], ["win32", false]]) checkScenarioFits(grain, platform, visible);
  const options = { scenario: "sidebar", before: "/x/a.app", after: "/x/b.app", out: "/x/film.mp4", mode: "dark", timeoutSeconds: 5 };
  assert.deepEqual([undefined, true].map((visible) => buildPlan({ ...options, visible }, { runId: "t", home: homedir() }).visible), [false, true]);
  assert.match(readFileSync(fileURLToPath(new URL("./film-flow-lib.mjs", import.meta.url)), "utf8"), /\.\.\.\(plan\.visible \? visibleDeps\(scenario\.actions, process\.env, \{ retina: plan\.retina \}\) : \{\}\)/);
  assert.equal(typeof executePlan, "function");
});

test("a 2x screen comes only with a visible film", { skip: process.platform === "win32" && "takes Mac apps" }, () => {
  const kind = process.platform === "linux" ? "tar.xz" : "app";
  const args = ["--scenario", "sidebar", "--before", `/x/a.${kind}`, "--after", `/x/b.${kind}`, "--out", "/x/film.mp4", "--dry-run"];
  assert.throws(() => parseArgs([...args, "--retina"]), (error) => error instanceof UsageError && /add --visible/.test(error.message));
  const planned = (...more) => buildPlan(parseArgs([...args, ...more]), { runId: "t", home: homedir() }).retina;
  assert.deepEqual([planned(), planned("--visible"), planned("--visible", "--retina")], [false, false, true]);
});

const fakeScreen = (then) => ["-e", `process.stdin.resume().on("end", () => process.exit(0)); ${then}`];

test("the 2x screen goes away with the film, also when that is killed", { skip: process.platform === "win32" && "a Mac tool" }, async (t) => {
  const dir = mkdtempSync(join(tmpdir(), "film-retina-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const film = (then) => `import { startRetinaScreen } from ${JSON.stringify(new URL("./film-flow-visible.mjs", import.meta.url).href)};
    const screen = await startRetinaScreen(process.execPath, ${JSON.stringify(fakeScreen('console.log("retina 1496x967 display 7")'))});
    console.log(screen.child.pid);
    ${then}`;
  for (const [then, status] of [["", 0], ['process.kill(process.pid, "SIGKILL")', null]]) {
    const ran = spawnSync(process.execPath, ["--input-type=module", "-e", film(then)], { encoding: "utf8", timeout: 60_000 });
    assert.equal(ran.status, status, ran.stderr);
    const pid = Number(ran.stdout);
    assert.ok(pid > 0, ran.stdout);
    const gone = () => { try { process.kill(pid, 0); return false; } catch { return true; } };
    await until(gone, 20, `the screen (${pid}) to go with its film`);
  }
});

test("the film waits until its 2x screen is gone, and ends one that hangs", async (t) => {
  const open = async (then, look = "process.exit(0)") => {
    const screen = await startRetinaScreen(process.execPath, ["-e", `if (process.argv[1] === "7") { ${look} } else { ${then}; console.log("retina 1496x967 display 7"); }`]);
    t.after(() => screen.child.kill("SIGKILL"));
    return screen;
  };
  const leaves = 'process.stdin.resume().on("end", () => setTimeout(() => process.exit(0), 300))';
  const slow = await open(leaves);
  checkRetinaScreen(slow);
  await endRetinaScreen(slow);
  assert.equal(slow.child.exitCode, 0, "it went by itself before the film let go of the pointer");
  assert.throws(() => checkRetinaScreen(slow), /ended during the film \(0\)/);
  await assert.rejects(endRetinaScreen(await open(leaves, "process.exit(1)")), /macOS still has the 2x screen/);
  const lost = { ...(await open(leaves)), program: "/no/such/program" };
  await assert.rejects(endRetinaScreen(lost), /The look for the 2x screen didn't start: spawn \/no\/such\/program ENOENT/);
  const stuck = await open("setInterval(() => {}, 1000)");
  await assert.rejects(endRetinaScreen(stuck, 200), /The 2x screen didn't end within 0 s/);
  assert.equal(stuck.child.signalCode, "SIGKILL");
});

test("a look for the 2x screen that hangs is ended with its film", { skip: process.platform === "win32" && "a Mac tool" }, () => {
  const film = `import { endRetinaScreen } from ${JSON.stringify(new URL("./film-flow-visible.mjs", import.meta.url).href)};
    const gone = { exitCode: 0, stdin: { destroy() {} } };
    await endRetinaScreen({ child: gone, program: "sleep", args: [], display: "60" }, 200).catch(({ message }) => console.log(message));`;
  const ran = spawnSync(process.execPath, ["--input-type=module", "-e", film], { encoding: "utf8", timeout: 20_000 });
  assert.match(ran.stdout, /The look for the 2x screen didn't end within 0 s/, ran.stderr);
  assert.deepEqual([ran.status, ran.signal], [0, null], "nothing keeps the film and its pointer lock alive");
});

test("the 2x screen's program starts only on GitHub's own Macs, and hears the film end from its first line", () => {
  const program = readFileSync(fileURLToPath(new URL("./film-flow-retina.mm", import.meta.url)), "utf8");
  assert.match(program, /\n  WatchForTheFilmsEnd\(\);\s*if \(!RunsOnHostedMac\(\)\) return Fail\([^]*initWithDescriptor/);
  assert.match(program, /while \(!done\(\) && !gFilmEnded &&/, "a wait for the screen ends with the film");
  assert.deepEqual(program.match(/CGDisplayIsOnline\([^)]*\)[^;]*/g), ["CGDisplayIsOnline(display) == 1"], "it answers -1 for a screen that is gone");
});

test("a 2x screen that doesn't come up stops the film and says why", async () => {
  await assert.rejects(startRetinaScreen(process.execPath, fakeScreen('console.log("macOS refused the virtual screen"); process.exit(1)')), /The 2x screen exited 1: macOS refused the virtual screen/);
  await assert.rejects(startRetinaScreen(process.execPath, fakeScreen("process.exit(0)")), /The 2x screen exited 0/);
  await assert.rejects(startRetinaScreen(process.execPath, fakeScreen(""), 300), /The 2x screen wasn't ready after 0\.3 s/);
});

test("the visible copy keeps its scratch folder and test input, and loses only what hides it", () => {
  const env = visibleEnvironment({ ARDIA_BACKGROUND: "1", ARDIA_FRAME_TAP: "/tap", ARDIA_DATA_DIR: "/data", ARDIA_TEST_INPUT: "1" }, { PATH: "/bin", ARDIA_BACKGROUND: "1" });
  assert.deepEqual(env, { PATH: "/bin", ARDIA_DATA_DIR: "/data", ARDIA_TEST_INPUT: "1" });
});

test("the film starts when the marker goes, ends with the scenario and refuses a recording that is too short", () => {
  const corner = [...Array(120).fill(true), ...Array(900).fill(false)];
  const goneMs = 1_000_000;
  const part = filmedPart({ corner, seconds: corner.length / VISIBLE_FPS, goneMs, endMs: goneMs + 8000 });
  assert.deepEqual([part.from, Number(part.length.toFixed(3)), part.firstFrameMs], [2, 8, goneMs]);
  assert.throws(() => filmedPart({ corner, seconds: 17, goneMs, endMs: goneMs + 15_500 }), /ended after 17\.0 s, before the scenario did/);
  assert.throws(() => filmedPart({ corner: corner.slice(120), seconds: 15, goneMs, endMs: goneMs + 1 }), /start is unknown/);
  assert.throws(() => filmedPart({ corner: [], seconds: 0, goneMs, endMs: goneMs + 1 }), /start is unknown/);
  assert.throws(() => filmedPart({ corner: corner.slice(0, 120), seconds: 2, goneMs, endMs: goneMs + 1 }), /never left/);
  for (const { actions } of Object.values(SCENARIOS)) {
    const waits = actions.reduce((sum, action) => sum + (action.ms ?? 0), 0) / 1000;
    assert.ok(recordingSeconds(actions) >= waits + 25);
  }
});

test("the picture is cut to the window the scenario is about, in the screen's own pixels and even sizes", () => {
  const small = { id: 1, x: 5, y: 5, width: 60, height: 60 };
  const main = { id: 2, x: 80, y: 80, width: 1281, height: 800 };
  const settings = { id: 3, x: 200, y: 100, width: 900, height: 600 };
  assert.equal(windowToShow("main", [small, main], [small, main, settings]), main);
  assert.equal(windowToShow("settings", [small, main], [main, small, settings, { ...small, id: 4 }]), settings);
  assert.throws(() => windowToShow("settings", [main], [main]), /no new window was open at its end/);
  assert.equal(cropTo(main, { pixels: 1920, points: 1920 }), "crop=1280:800:80:80");
  assert.equal(cropTo(main, { pixels: 3840, points: 1920 }), "crop=2562:1600:160:160");
  assert.equal(cropTo({ ...main, x: -4 }, { pixels: 1920, points: 1920 }), "crop=1280:800:0:80");
});

test("a recorder that never ends fails the film instead of holding the pointer lock", { skip: process.platform === "win32" && "drives sleep" }, async (t) => {
  const stuck = spawn("sleep", ["600"], { stdio: "ignore" });
  t.after(() => stuck.kill("SIGKILL"));
  await assert.rejects(endsWithin(stuck, 200, "screencapture"), /screencapture didn't end within 0 s/);
  assert.equal(stuck.signalCode, "SIGKILL", "it was ended, and its exit was waited for");
  assert.throws(() => process.kill(stuck.pid, 0), { code: "ESRCH" });
  const done = spawn("sleep", ["0"], { stdio: "ignore" });
  await endsWithin(done, 30_000, "screencapture");
  await endsWithin(done, 0, "screencapture");
});

test("a change of texture alone counts as movement only where the scenario is about texture", () => {
  const { width, height } = { width: 160, height: 100 };
  const picture = (value) => Buffer.from(Array.from({ length: width * height }, (_, at) => (at < 400 ? 200 : value)));
  const plain = [picture(20), picture(20)];
  const looks = (grain) => (_path, texture) => (texture ? [picture(0), picture(grain)] : plain);
  const moves = (grain, texture) => inspectFootage("x.mp4", { mode: "dark", side: "before", texture, sample: looks(grain) }).moves;
  assert.deepEqual([moves(40, true), moves(0, true), moves(40, false)], [true, false, false]);
});
