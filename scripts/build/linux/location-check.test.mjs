import assert from "node:assert/strict";
import { appendFileSync, chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { POSITION, answerOf, judge, parseArgs, runCheck, startGeoClue } from "./location-check.mjs";

const HEARD = [["GetClient", null], ["DesktopId", "ardia"], ["RequestedAccuracyLevel", 4], ["Start", null], ["RequestedAccuracyLevel", 8]].map(([call, value]) => ({ call, value }));

function fakeApp({ installsProvider, ignoresBlock, heard, onQuit }) {
  return `#!/usr/bin/env node
import { appendFileSync } from "node:fs";
import net from "node:net";
import { join } from "node:path";

const rules = {};
const tabs = [];
let drawn = false;
const answer = ({ method, params }) => {
  if (method === "hello") return { app: "Ardia", version: "0.2.53", protocol: 4 };
  if (method === "status") return { started: true, windows: 1 };
  if (method === "debug.windows") {
    const windows = [{ category: "main", first_frame_drawn: drawn }];
    drawn = true;
    return { windows };
  }
  if (method === "new_tab" && !drawn) throw new Error("new_tab came before the first frame");
  if (method === "sites.set") return (rules[params.origin] = params.value) && {};
  if (method === "list_tabs") return tabs;
  if (method === "quit") {
    if (${Boolean(onQuit)}) appendFileSync(process.env.DBUS_SYSTEM_BUS_ADDRESS, JSON.stringify({ call: "Quit" }) + "\\n");
    return { quitting: true };
  }
  const allowed = ${ignoresBlock} || rules[new URL(params.url).origin] === "allow";
  const found = allowed && ${installsProvider};
  if (found) appendFileSync(process.env.DBUS_SYSTEM_BUS_ADDRESS, ${JSON.stringify(heard.map((call) => JSON.stringify(call)).join("\n") + "\n")});
  const result = found ? ${JSON.stringify(POSITION)} : allowed ? "error 2" : "error 1";
  tabs.push({ id: "tab-" + tabs.length, title: "location: " + result + " then " + result });
  return { tab: tabs.at(-1).id };
};
const server = net.createServer((socket) => {
  let rest = "";
  socket.setEncoding("utf8").on("data", (chunk) => {
    const lines = (rest + chunk).split("\\n");
    rest = lines.pop();
    for (const request of lines.map((line) => JSON.parse(line))) {
      socket.write(JSON.stringify({ id: request.id, result: answer(request) }) + "\\n");
      if (request.method === "quit") socket.end(() => server.close(() => process.exit(0)));
    }
  });
});
server.listen(join(process.env.ARDIA_DATA_DIR, "ArdiaControl.sock"));
`;
}

function check(t, behaviour, flags = [], alive = () => {}) {
  const dir = mkdtempSync(join(tmpdir(), "location-check-test-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const runtime = join(dir, "app/lib/ardia");
  mkdirSync(runtime, { recursive: true });
  writeFileSync(join(runtime, "libardia_app.so"), "so");
  writeFileSync(join(runtime, "chrome"), fakeApp({ installsProvider: true, ignoresBlock: false, heard: HEARD, ...behaviour }));
  chmodSync(join(runtime, "chrome"), 0o755);
  const heard = join(dir, "heard");
  appendFileSync(heard, "");
  let stopped = false;
  const geoclue = async () => ({
    address: heard,
    get calls() {
      return readFileSync(heard, "utf8").split("\n").filter(Boolean).map((line) => JSON.parse(line));
    },
    alive: () => alive(heard),
    stop: () => (stopped = true),
  });
  const out = join(dir, "out");
  const run = runCheck(parseArgs(["--app", join(dir, "app"), "--out", out, "--no-xvfb", ...flags]), { geoclue });
  return { run, report: () => readFileSync(join(out, "location-check.md"), "utf8"), stopped: () => stopped, out };
}

test("the arguments name one package and a report folder", () => {
  const parsed = parseArgs(["--package", "/tmp/a.tar.xz", "--out", "/tmp/out", "--allow-old-engine"]);
  assert.deepEqual([parsed.pkg, parsed.out, parsed.allowOldEngine, parsed.noXvfb], ["/tmp/a.tar.xz", "/tmp/out", true, false]);
  assert.throws(() => parseArgs(["--out", "/tmp/out"]), /exactly one of --app and --package/);
  assert.throws(() => parseArgs(["--app", "/tmp/a"]), /--out is required/);
  assert.throws(() => parseArgs(["--app", "--out"]), /--app needs a value/);
  assert.throws(() => parseArgs(["--app", "/tmp/a", "--nope"]), /unknown argument --nope/);
});

test("a page's title holds both answers once both requests ended", () => {
  assert.equal(answerOf("location: waiting"), null);
  assert.equal(answerOf(undefined), null);
  assert.deepEqual(answerOf(`location: ${POSITION} then error 3`), [POSITION, "error 3"]);
});

test("each way GeoClue can be asked wrongly is a problem of its own", () => {
  const right = { allowed: [POSITION, POSITION], blocked: ["error 1", "error 1"], calls: HEARD };
  assert.deepEqual(judge(right), { refused: [], problems: [], missingProvider: false });
  assert.match(judge({ ...right, blocked: [POSITION, POSITION] }).refused[0], /not a refusal/);
  assert.match(judge({ ...right, calls: [...HEARD, HEARD[0]] }).problems[0], /2 times, not once/);
  assert.match(judge({ ...right, calls: HEARD.filter(({ call }) => call !== "DesktopId") }).problems[0], /desktop id/);
  assert.match(judge({ ...right, calls: HEARD.slice(0, 4) }).problems[0], /accuracy levels/);
});

test("the location check waits for the first frame before opening tabs and reports both answers", async (t) => {
  const { run, report, stopped, out } = check(t);
  await run;
  assert.match(report(), /PASS {2}first frame -> drawn.*\n(?:WARN {2}slow start.*\n)?PASS {2}a blocked site was refused.*\nPASS {2}an allowed site got 48\.8584,2\.2945 from GeoClue/);
  assert.equal(JSON.parse(readFileSync(join(out, "results.json"), "utf8")).calls.length, HEARD.length);
  assert.ok(stopped() && existsSync(join(out, "location.stdout.log")));
});

test("an app that never installs the provider fails, or is a known gap with an older engine (#12417)", async (t) => {
  const strict = check(t, { installsProvider: false });
  await assert.rejects(strict.run, /the allowed page got error 2 then error 2, .*asked for a client 0 times/);
  assert.match(strict.report(), /^FAIL/m);
  const old = check(t, { installsProvider: false }, ["--allow-old-engine"]);
  await old.run;
  assert.match(old.report(), /^GAP .*built before #12417/m);
});

test("a blocked site that gets a position fails with any engine", async (t) => {
  await assert.rejects(check(t, { ignoresBlock: true }, ["--allow-old-engine"]).run, /not a refusal; GeoClue heard of the blocked page's request/);
});

test("only a provider that was never installed counts as the older engine's gap", async (t) => {
  const unavailable = ["error 2", "error 2"];
  const blocked = ["error 1", "error 1"];
  assert.equal(judge({ allowed: unavailable, blocked, calls: [] }).missingProvider, true);
  assert.equal(judge({ allowed: unavailable, blocked, calls: HEARD }).missingProvider, false);
  assert.equal(judge({ allowed: ["error 3", "error 3"], blocked, calls: [] }).missingProvider, false);
  assert.equal(judge({ allowed: [POSITION, POSITION], blocked, calls: [] }).missingProvider, false);
  const wrongId = HEARD.map((one) => (one.call === "DesktopId" ? { ...one, value: "chromium" } : one));
  await assert.rejects(check(t, { heard: wrongId }, ["--allow-old-engine"]).run, /desktop id \["chromium"\], not ardia/);
  await assert.rejects(check(t, { heard: HEARD.slice(0, 4) }, ["--allow-old-engine"]).run, /accuracy levels \[4\], not 4 then 8/);
});

test("a location service that dies during the check fails it with any engine", async (t) => {
  const dead = check(t, { installsProvider: false }, ["--allow-old-engine"], () => {
    throw new Error("python3 exited (code=1, signal=null) during the check");
  });
  await assert.rejects(dead.run, /python3 exited \(code=1, signal=null\) during the check/);
  assert.doesNotMatch(dead.report(), /^GAP/m);
});

test("a service that exits after it was ready is reported, and one that is stopped isn't", async (t) => {
  const dir = mkdtempSync(join(tmpdir(), "location-service-test-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  writeFileSync(join(dir, "dbus-daemon"), "#!/bin/sh\necho address\nexec sleep 30\n");
  chmodSync(join(dir, "dbus-daemon"), 0o755);
  const path = process.env.PATH;
  process.env.PATH = `${dir}:${path}`;
  t.after(() => (process.env.PATH = path));
  const dies = await startGeoClue(dir, ["sh", "-c", "echo ready; sleep 0.2; exit 3"]);
  dies.alive();
  for (const deadline = Date.now() + 5_000; Date.now() < deadline; ) {
    try {
      dies.alive();
    } catch {
      break;
    }
    await new Promise((done) => setTimeout(done, 20));
  }
  assert.throws(() => dies.alive(), /sh exited \(code=3, signal=null\) during the check/);
  await dies.stop();
  const lives = await startGeoClue(dir, ["sh", "-c", "echo ready; exec sleep 30"]);
  await lives.stop();
  lives.alive();
});

test("a location service that dies while Ardia quits fails the check", async (t) => {
  let quit = false;
  const dead = check(t, { onQuit: true }, [], (heard) => {
    quit ||= readFileSync(heard, "utf8").includes("Quit");
    if (quit) throw new Error("dbus-daemon exited (code=1, signal=null) during the check");
  });
  await assert.rejects(dead.run, /dbus-daemon exited/);
  assert.ok(quit, "the service was alive until Ardia quit");
});
