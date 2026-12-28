import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import { launchEnv, until, whyNotSafe } from "./kill-while-deleting-lib.mjs";
import { landed, verdict } from "./kill-while-deleting.mjs";

const here = (name) => fileURLToPath(new URL(name, import.meta.url));
const unix = { skip: process.platform === "win32" ? "the script drives a Unix socket" : false, concurrency: 2 };

const FAKE = "kill-while-deleting-fake.mjs";
function appIn(home, ...beside) {
  const folder = join(home, "app");
  mkdirSync(folder);
  for (const name of beside) writeFileSync(join(folder, name), "");
  const app = join(folder, FAKE);
  copyFileSync(here(FAKE), app);
  return app;
}

async function run(fault, ...more) {
  const home = mkdtempSync("/tmp/kd-");
  try {
    const child = spawn(process.execPath, [here("kill-while-deleting.mjs"), "--app", appIn(home, "libardia_app.so"), "--jobs", "4", "--report", join(home, "report.json"), ...more], { env: { ...process.env, HOME: home, FAKE_ARDIA: fault, KILL_WHILE_DELETING_PACE: "0.25" } });
    let said = "";
    for (const stream of [child.stdout, child.stderr]) stream.on("data", (chunk) => { said += chunk; });
    const status = await new Promise((done) => { child.once("close", done); });
    return { status, said, report: JSON.parse(readFileSync(join(home, "report.json"), "utf8")), kept: readdirSync(home).filter((name) => name.startsWith(".ardia-kill-")), cases: readdirSync(home).filter((name) => name.startsWith(".ardia-kill-")).flatMap((name) => readdirSync(join(home, name))).filter((name) => /^c\d+$/.test(name)) };
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
}

test("where a kill landed is read from what it left on disk", () => {
  assert.equal(landed({ named: true, noted: false, staged: false, whole: true }), "before the save");
  assert.equal(landed({ named: true, noted: false, staged: true, whole: true }), "during the save");
  assert.equal(landed({ named: false, noted: true, staged: false, whole: true }), "after the save");
  assert.equal(landed({ named: false, noted: true, staged: false, whole: false }), "while the data went");
  assert.equal(landed({ named: false, noted: false, staged: false, whole: false }), "after everything");
});

test("a run passes only when every kind of kill was reached and nothing failed", () => {
  const wanted = [{ scenario: "own", killed: "during the save" }];
  const hit = { scenario: "own", killed: "during the save", problems: [] };
  assert.equal(verdict([hit], wanted).status, 0);
  assert.equal(verdict([{ ...hit, scenario: "shared" }], wanted).status, 2);
  assert.equal(verdict([], wanted).status, 2);
  assert.equal(verdict([{ ...hit, problems: ["data left"] }], wanted).status, 1);
});

test("kills of the app", unix, async (t) => {
  const cases = [
    ["", 0, /0 failed/, []],
    ["data-first", 1, /the save wasn't finished, but data of (gone|guest) was already gone/, ["--only", "saving"]],
    ["forgets", 1, /cookies left: /, ["--only", "saved"]],
    ["neighbour", 1, /the neighbour's files changed: touched/, ["--only", "own saved"]],
    ["opens-neighbour", 1, /FAIL {2}ordinary restarts\n {6}two restarts changed 1 files in Profile neighbour, which no window uses: LOG\n/, ["--only", "restarts"]],
    ["crashes", 1, /FAIL {2}ordinary restarts\n {6}start 1 didn't quit cleanly: SIGKILL\n {6}start 2 didn't quit cleanly: SIGKILL\n/, ["--only", "restarts"]],
    ["keeps-name", 1, /still mentioned in names\.json/, ["--only", "shared saved"]],
    ["loses-history", 1, /gone came back without its history/, ["--only", "own confirmed+0ms"]],
    ["saves-first", 2, /NOT REACHED {2}own: no kill landed before the save\nNOT REACHED {2}shared: no kill landed before the save/, ["--only", "confirmed+0ms"]],
    ["loses-container", 1, /guest came back without its container/, ["--only", "shared confirmed+0ms"]],
  ];
  await Promise.all(cases.map(([fault, status, said, more]) => t.test(fault || "an app that finishes noted deletions passes", async () => {
    const result = await run(fault, ...more);
    assert.equal(result.status, status, result.said);
    assert.match(result.said, said);
    assert.equal(result.kept.length, status === 1 ? 1 : 0, "the throwaway folder is kept only after a failure");
    if (status === 0) {
      assert.match(result.said, /PASS {2}ordinary restarts\n/);
      const landings = new Set(result.report.results.map((one) => `${one.scenario} ${one.killed}`));
      for (const scenario of ["own", "shared"]) for (const where of ["before the save", "during the save", "after the save", "while the data went"]) assert.ok(landings.has(`${scenario} ${where}`), `${scenario} ${where}\n${result.said}`);
    }
  })));
});

test("a build that could open the real profile is refused before anything starts", { skip: unix.skip }, async () => {
  const home = mkdtempSync("/tmp/kd-");
  try {
    const app = appIn(home);
    assert.match(whyNotSafe(app, "linux"), /no libardia_app\.so beside it/);
    writeFileSync(join(home, "app", "ardia-ui"), "");
    assert.match(whyNotSafe(app, "linux"), /no libardia_app\.so beside it/);
    writeFileSync(join(home, "app", "libardia_app.so"), "");
    assert.match(whyNotSafe(app, "linux"), /comes with ardia-ui/);
    rmSync(join(home, "app", "ardia-ui"));
    assert.equal(whyNotSafe(app, "linux"), null);
    if (process.platform !== "linux") return;
    rmSync(join(home, "app", "libardia_app.so"));
    const child = spawn(process.execPath, [here("kill-while-deleting.mjs"), "--app", app], { env: { ...process.env, HOME: home } });
    let said = "";
    child.stderr.on("data", (chunk) => { said += chunk; });
    assert.equal(await new Promise((done) => { child.once("close", done); }), 64);
    assert.match(said, /Nothing was started/);
    assert.deepEqual(readdirSync(home), ["app"]);
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
});

test("the app gets none of the person's own Ardia settings or folders", () => {
  const theirs = { PATH: "/bin", HOME: "/home/me", ARDIA_CONFIG_HOME: "/home/me/.config", ARDIA_DATA_DIR: "/home/me/data", CHROME_CONFIG_HOME: "/home/me/chrome", XDG_CONFIG_HOME: "/home/me/.config" };
  const env = launchEnv({ root: "/scratch", data: "/scratch/config/ardia" }, theirs, "linux");
  assert.equal(env.PATH, "/bin");
  assert.equal(env.ARDIA_DATA_DIR, "/scratch/config/ardia");
  assert.deepEqual(Object.entries(env).filter(([, value]) => value.includes("/home/me")), []);
});

test("a home folder too long for the control socket is refused before the app starts", { skip: unix.skip }, async () => {
  const home = mkdtempSync("/tmp/kd-");
  try {
    const long = join(home, "a-home-folder-with-a-name-that-is-far-too-long");
    mkdirSync(long);
    const child = spawn(process.execPath, [here("kill-while-deleting.mjs"), "--app", appIn(home, "libardia_app.so")], { env: { ...process.env, HOME: long } });
    let said = "";
    child.stderr.on("data", (chunk) => { said += chunk; });
    assert.notEqual(await new Promise((done) => { child.once("close", done); }), 0);
    assert.match(said, /too long for Ardia's control socket/);
    assert.deepEqual(readdirSync(long), []);
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
});

test("--keep keeps the folder of a case that passed", unix, async () => {
  const kept = await run("", "--only", "own confirmed+0ms", "--keep");
  assert.equal(kept.status, 0, kept.said);
  assert.deepEqual(kept.cases, ["c1"]);
});

test("a stopped run leaves no app behind", { skip: unix.skip }, async () => {
  const home = mkdtempSync("/tmp/kd-");
  try {
    const child = spawn(process.execPath, [here("kill-while-deleting.mjs"), "--app", appIn(home, "libardia_app.so"), "--only", "own confirmed"], { env: { ...process.env, HOME: home, KILL_WHILE_DELETING_PACE: "1" }, stdio: ["ignore", "pipe", "inherit"] });
    const apps = () => execFileSync("ps", ["-axww", "-o", "pid=,ppid=,args="], { encoding: "utf8" }).split("\n").map((line) => line.trim().split(/\s+/))
      .filter(([, parent, ...args]) => Number(parent) === child.pid && args.some((one) => one.endsWith(FAKE))).map(([pid]) => Number(pid));
    await new Promise((done) => { child.stdout.once("data", done); });
    const started = await until(() => { const found = apps(); return found.length > 0 && found; }, 20, "a running app");
    child.kill("SIGTERM");
    assert.equal(await new Promise((done) => { child.once("exit", done); }), 143);
    const ended = (pid) => { try { process.kill(pid, 0); return false; } catch (problem) { return problem.code === "ESRCH"; } };
    await until(() => started.every(ended), 5, "the end of the stopped run's apps");
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
});

test("wrong usage says how to use it and starts nothing", async () => {
  const child = spawn(process.execPath, [here("kill-while-deleting.mjs"), "--app", "/nowhere"]);
  let said = "";
  child.stderr.on("data", (chunk) => { said += chunk; });
  assert.equal(await new Promise((done) => { child.once("close", done); }), 64);
  assert.match(said, /usage: node scripts\/agent\/kill-while-deleting\.mjs/);
});
