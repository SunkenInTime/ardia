import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { SCENARIOS, UsageError, assertHostedMac, buildPlan, checkScenarioFits, executePlan, inspectFootage } from "./film-flow-lib.mjs";
import { VISIBLE_FPS, cropTo, endsWithin, filmedPart, recordingSeconds, visibleDeps, visibleEnvironment, whyNotVisible, windowToShow } from "./film-flow-visible.mjs";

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
  if (process.platform === "darwin") await assert.rejects(launch({ ...env, ...HOSTED, AC_LOCKED_HELD: "" }), /needs scripts\/agent\/locked pointer/);
  assert.equal(existsSync(join(dir, "ran")), false);
});

test("only a plan that asks for it films visibly, and what macOS draws can't be filmed hidden", { skip: process.platform === "win32" && "takes Mac apps" }, async () => {
  const grain = SCENARIOS["sidebar-grain"];
  assert.throws(() => checkScenarioFits(grain, "darwin"), /add --visible/);
  for (const [platform, visible] of [["darwin", true], ["linux", false], ["win32", false]]) checkScenarioFits(grain, platform, visible);
  const options = { scenario: "sidebar", before: "/x/a.app", after: "/x/b.app", out: "/x/film.mp4", mode: "dark", timeoutSeconds: 5 };
  assert.deepEqual([undefined, true].map((visible) => buildPlan({ ...options, visible }, { runId: "t", home: homedir() }).visible), [false, true]);
  assert.match(readFileSync(fileURLToPath(new URL("./film-flow-lib.mjs", import.meta.url)), "utf8"), /\.\.\.\(plan\.visible \? visibleDeps\(scenario\.actions\) : \{\}\)/);
  assert.equal(typeof executePlan, "function");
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
