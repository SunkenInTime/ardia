import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { GPUI_PHASES, GpuiControl, NEW_WINDOW_MARK, SOCKET, clientFromSignature, gpuiOps, gpuiPhaseProblems, gpuiSeedSession, isGpuiApp, readyForGpui, socketPathLimit, socketPathProblem } from "./driver.mjs";
import { buildSeed } from "./seed.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const BENCH_CLIENT = { key: "code:0123abcd:/opt/bench/bin/node", path: "/opt/bench/bin/node" };
const scratch = () => mkdtempSync(join(tmpdir(), "driver-test-"));

function fakeGpuiApp(dir) {
  const app = join(dir, "Fake.app");
  mkdirSync(join(app, "Contents"), { recursive: true });
  writeFileSync(join(app, "Contents/Info.plist"), `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>ArdiaMacApp</key><string>gpui</string><key>CFBundleShortVersionString</key><string>9.9.9</string></dict></plist>`);
  return app;
}

test("native-bench's default phases all run against the GPUI app", () => {
  assert.deepEqual(gpuiPhaseProblems(["launch", "session", "throttle", "sample"]), []);
  assert.deepEqual(gpuiPhaseProblems(["launch", "session", "windows", "churn", "prepare"]), []);
  assert.ok(GPUI_PHASES.includes("throttle") && GPUI_PHASES.includes("sample"));
});

test("a phase that still needs the JS bench channel is named before anything runs", () => {
  const [problem] = gpuiPhaseProblems(["launch", "newtabkey", "loading"]);
  assert.match(problem, /can't run newtabkey, loading/);
  assert.doesNotMatch(problem, /can't run launch/);
});

test("native-bench refuses a GPUI run with a JS-only phase before it prepares or launches anything", () => {
  const dir = scratch();
  try {
    const app = fakeGpuiApp(dir);
    assert.equal(isGpuiApp(app), true);
    const out = join(dir, "out");
    const r = spawnSync(process.execPath, [join(here, "native-bench.mjs"), "--app", app, "--out", out, "--only", "launch,newtabkey"], { encoding: "utf8", timeout: 30_000 });
    assert.equal(r.status, 64, r.stderr);
    assert.match(r.stderr, /can't run newtabkey/);
    assert.throws(() => statSync(join(out, ".tools")), /ENOENT/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

const dataDirWithSocketBytes = (bytes) => `/${"d".repeat(bytes - SOCKET.length - 2)}`;

test("the control socket path limit is the platform's sun_path size less its terminator, and Windows pipes have none", () => {
  assert.equal(socketPathLimit("darwin"), 103);
  assert.equal(socketPathLimit("linux"), 107);
  assert.equal(socketPathLimit("freebsd"), 103);
  assert.equal(socketPathLimit("win32"), null);
  for (const [platform, limit] of [["darwin", 103], ["linux", 107]]) {
    const fits = dataDirWithSocketBytes(limit);
    assert.equal(Buffer.byteLength(join(fits, SOCKET)), limit);
    assert.equal(socketPathProblem(fits, platform), "", platform);
    assert.match(socketPathProblem(`${fits}d`, platform), new RegExp(`${limit + 1} bytes, past ${platform}'s ${limit}-byte Unix socket path limit`));
  }
  assert.equal(socketPathProblem(dataDirWithSocketBytes(106), "linux"), "");
  assert.equal(socketPathProblem(dataDirWithSocketBytes(400), "win32"), "");
});

test("GpuiControl.open names a socket path past the limit at once instead of waiting for it", { skip: process.platform === "win32" && "Windows uses a named pipe" }, async () => {
  let polled = 0;
  const alive = () => (polled += 1) > 0;
  await assert.rejects(GpuiControl.open(dataDirWithSocketBytes(socketPathLimit() + 1), { timeoutMs: 30_000, alive }), /-byte Unix socket path limit/);
  assert.equal(polled, 0, "open waited for the socket before naming its path too long");
});

test("native-bench refuses a GPUI run whose template's control socket path is too long before it prepares or launches anything", () => {
  const dir = scratch();
  try {
    const app = fakeGpuiApp(dir);
    const out = join(dir, "o".repeat(120));
    const r = spawnSync(process.execPath, [join(here, "native-bench.mjs"), "--app", app, "--out", out, "--only", "launch"], { encoding: "utf8", timeout: 30_000 });
    assert.equal(r.status, 64, r.stderr);
    assert.match(r.stderr, /template\/ArdiaControl\.sock is \d+ bytes, past \w+'s \d+-byte Unix socket path limit/);
    assert.throws(() => statSync(join(out, ".tools")), /ENOENT/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("native-bench leaves the template's socket path alone for a seeded template, which it writes without launching", () => {
  const dir = scratch();
  try {
    const app = fakeGpuiApp(dir);
    const out = join(dir, "o".repeat(120));
    const r = spawnSync(process.execPath, [join(here, "native-bench.mjs"), "--app", app, "--out", out, "--seed", "big", "--only", "prepare"], { encoding: "utf8", timeout: 60_000 });
    assert.notEqual(r.status, 64, r.stderr);
    assert.doesNotMatch(r.stderr, /Unix socket path limit/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("the big seed gets the same GPUI setup as the one-tab seed: control on, the bench approved, the window rule", () => {
  const dir = scratch();
  try {
    for (const [name, value] of Object.entries(buildSeed("http://127.0.0.1:9476", "9.9.9", { tabs: 5 }))) if (name !== "perf-probe") writeFileSync(join(dir, name), JSON.stringify(value));
    assert.notEqual(JSON.parse(readFileSync(join(dir, "session.json"), "utf8")).settings.cliControl, true);
    readyForGpui(dir, BENCH_CLIENT);
    const session = JSON.parse(readFileSync(join(dir, "session.json"), "utf8"));
    assert.equal(session.settings.cliControl, true);
    assert.equal(session.settings.searchSuggestions, false);
    assert.ok(session.tabs.length >= 5);
    const approvals = join(dir, "ArdiaControlApprovals.json");
    assert.equal(statSync(approvals).mode & 0o777, 0o600);
    const [approval] = JSON.parse(readFileSync(approvals, "utf8"));
    assert.deepEqual([approval.key, approval.path], [BENCH_CLIENT.key, BENCH_CLIENT.path]);
    const [rule] = JSON.parse(readFileSync(join(dir, "air-traffic.json"), "utf8")).rules;
    assert.deepEqual([rule.open, rule.when.text, rule.enabled], ["window", NEW_WINDOW_MARK, true]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("the approval key follows the client's signature: its team and identifier, else its code hash and path", () => {
  assert.deepEqual(clientFromSignature("Identifier=com.example.tool\nTeamIdentifier=ABCDE12345\nCDHash=ff00\n", "/usr/local/bin/tool"),
    { key: "team:ABCDE12345:com.example.tool", path: "/usr/local/bin/tool" });
  assert.deepEqual(clientFromSignature("Identifier=node-555\nSignature=adhoc\nCDHash=8a6a5f37\nTeamIdentifier=not set\n", "/opt/node"),
    { key: "code:8a6a5f37:/opt/node", path: "/opt/node" });
  assert.throws(() => clientFromSignature("/opt/node: code object is not signed at all\n", "/opt/node"), /no code signature/);
});

test("an app is the GPUI app by its Info.plist, read without macOS tools for an XML plist", () => {
  const dir = scratch();
  try {
    assert.equal(isGpuiApp(fakeGpuiApp(dir)), true);
    const rn = join(dir, "Rn.app");
    mkdirSync(join(rn, "Contents"), { recursive: true });
    writeFileSync(join(rn, "Contents/Info.plist"), "<plist><dict><key>CFBundleName</key><string>Ardia</string></dict></plist>");
    assert.equal(isGpuiApp(rn), true, "a bundle with no main.jsbundle is the GPUI app, as a local GPUI build is");
    mkdirSync(join(rn, "Contents/Resources"), { recursive: true });
    writeFileSync(join(rn, "Contents/Resources/main.jsbundle"), "");
    assert.equal(isGpuiApp(rn), false);
    assert.equal(isGpuiApp(join(dir, "Missing.app")), false);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("the one-tab seed turns control on and keeps the settings it's given", () => {
  const session = gpuiSeedSession("http://127.0.0.1:9476/static?id=seed", { cliControl: false, unloadProfilesAfter: "5m" });
  assert.equal(session.settings.cliControl, true);
  assert.equal(session.settings.unloadProfilesAfter, "5m");
  assert.equal(session.tabs[0].url, "http://127.0.0.1:9476/static?id=seed");
});

test("activateWhere activates the focused window's matching tab", async () => {
  const calls = [];
  const ctl = {
    must: async (method, params) => {
      calls.push([method, params]);
      return method === "windows" ? [{ id: "w1", kind: "normal", focused: true, tabs: [{ id: "a", url: "x?id=t1" }, { id: "b", url: "x?id=seed" }] }] : {};
    },
  };
  await gpuiOps.activateWhere(ctl, (url) => url.includes("id=seed"));
  assert.deepEqual(calls.at(-1), ["activate_tab", { tab: "b" }]);
  await assert.rejects(gpuiOps.activateWhere(ctl, (url) => url.includes("nope")), /no tab/);
});
