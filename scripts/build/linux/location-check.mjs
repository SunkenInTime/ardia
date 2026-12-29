#!/usr/bin/env node
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import http from "node:http";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { endSoon } from "../../lib/end-soon.mjs";
import { launchArdia, quitArdia } from "./drm-check.mjs";
import { checkLayout, resolveAppLayout, seedSession, unpackPackage } from "./smoke.mjs";
import { waitForFirstFrame } from "./smoke-start.mjs";

const USAGE = `usage: node scripts/build/linux/location-check.mjs (--app DIR | --package FILE) --out DIR [--no-xvfb] [--no-sandbox] [--allow-old-engine]

Proves a packaged Linux GPUI Ardia gives a site the position GeoClue reports (#12417). It starts a system bus of its
own with fake_geoclue.py on it, launches Ardia against that bus, allows location for one loopback origin and blocks it
for another, and opens a page on each that calls getCurrentPosition. The allowed page must get the fake position for a
coarse and a precise request, GeoClue must see Ardia ask for city and then exact accuracy, and the blocked page must be
refused without GeoClue hearing of it. Writes location-check.md, results.json and Ardia's logs to --out.
--allow-old-engine reports one outcome as a known gap, for an engine built before the fix: both requests end with error 2
and GeoClue was never asked. Any other wrong answer still fails.`;

export const FAKE_GEOCLUE = fileURLToPath(new URL("./fake_geoclue.py", import.meta.url));
export const POSITION = "48.8584,2.2945";
const PAGE = `<!doctype html><title>location: waiting</title><script>
const ask = (enableHighAccuracy) => new Promise((done) => navigator.geolocation.getCurrentPosition(
  ({ coords }) => done(coords.latitude + "," + coords.longitude), ({ code }) => done("error " + code),
  { enableHighAccuracy, maximumAge: 0, timeout: 20000 }));
ask(false).then(async (coarse) => { document.title = "location: " + coarse + " then " + await ask(true); });
</script>`;

export function parseArgs(argv) {
  const options = { app: null, pkg: null, out: null, noXvfb: false, noSandbox: false, allowOldEngine: false, help: false };
  const paths = { "--app": "app", "--package": "pkg", "--out": "out" };
  const flags = { "--no-xvfb": "noXvfb", "--no-sandbox": "noSandbox", "--allow-old-engine": "allowOldEngine", "-h": "help", "--help": "help" };
  for (let i = 0; i < argv.length; i += 1) {
    if (flags[argv[i]]) options[flags[argv[i]]] = true;
    else if (!paths[argv[i]]) throw new Error(`unknown argument ${argv[i]}`);
    else if (!argv[i + 1] || argv[i + 1].startsWith("--")) throw new Error(`${argv[i]} needs a value`);
    else options[paths[argv[i]]] = resolve(argv[(i += 1)]);
  }
  if (options.help) return options;
  if (Boolean(options.app) === Boolean(options.pkg)) throw new Error("pass exactly one of --app and --package");
  if (!options.out) throw new Error("--out is required");
  return options;
}

export function answerOf(title) {
  return /^location: (.+) then (.+)$/.exec(title ?? "")?.slice(1) ?? null;
}

export function judge({ allowed, blocked, calls }) {
  const asked = (name) => calls.filter(({ call }) => call === name).map(({ value }) => value);
  const problems = [];
  if (allowed.some((answer) => answer !== POSITION)) problems.push(`the allowed page got ${allowed.join(" then ")}, not ${POSITION} twice`);
  if (asked("GetClient").length !== 1) problems.push(`GeoClue was asked for a client ${asked("GetClient").length} times, not once`);
  if (asked("DesktopId").join() !== "ardia") problems.push(`GeoClue heard the desktop id ${JSON.stringify(asked("DesktopId"))}, not ardia`);
  if (asked("RequestedAccuracyLevel").join() !== "4,8") problems.push(`GeoClue heard the accuracy levels ${JSON.stringify(asked("RequestedAccuracyLevel"))}, not 4 then 8`);
  const missingProvider = !calls.length && allowed.every((answer) => answer === "error 2");
  const refused = blocked.every((answer) => answer === "error 1") ? [] : [`the blocked page got ${blocked.join(" then ")}, not a refusal`];
  return { refused, problems, missingProvider };
}

function lines(proc, onLine) {
  let rest = "";
  proc.stdout.setEncoding("utf8").on("data", (chunk) => {
    const parts = (rest + chunk).split("\n");
    rest = parts.pop();
    parts.forEach(onLine);
  });
}

export async function startGeoClue(dir, service = ["python3", "-I", FAKE_GEOCLUE]) {
  const config = join(dir, "bus.conf");
  const address = `unix:path=${join(dir, "bus")}`;
  writeFileSync(config, `<busconfig><listen>${address}</listen><auth>EXTERNAL</auth><policy context="default">
<allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>`);
  const calls = [];
  const procs = [];
  let stopping = false;
  let broken = null;
  const started = (command, args, env, onLine) => new Promise((ready, failed) => {
    const proc = spawn(command, args, { env: { ...process.env, ...env }, stdio: ["ignore", "pipe", "inherit"] });
    procs.push({ proc, closed: new Promise((done) => proc.once("close", done)) });
    const fail = (error) => {
      if (!stopping) broken ??= error;
      failed(error);
    };
    proc.on("error", fail);
    proc.on("exit", (code, signal) => fail(new Error(`${command} exited (code=${code}, signal=${signal}) during the check`)));
    lines(proc, (line) => onLine(line, ready));
  });
  const stop = () => {
    stopping = true;
    procs.reverse().forEach(({ proc }) => proc.kill());
    return Promise.all(procs.map(({ closed }) => closed));
  };
  const alive = () => {
    if (broken) throw broken;
  };
  try {
    await started("dbus-daemon", [`--config-file=${config}`, "--nofork", "--print-address"], {}, (_, ready) => ready());
    await started(service[0], service.slice(1), { DBUS_SYSTEM_BUS_ADDRESS: address }, (line, ready) => (line === "ready" ? ready() : calls.push(JSON.parse(line))));
  } catch (error) {
    await stop();
    throw error;
  }
  return { address, calls, alive, stop };
}

export async function runCheck(options, { geoclue: startService = startGeoClue } = {}) {
  mkdirSync(options.out, { recursive: true });
  const scratch = mkdtempSync(join(tmpdir(), "ardia-location-"));
  const dataDir = join(scratch, "data");
  mkdirSync(dataDir);
  const results = [];
  const server = http.createServer((_, res) => res.writeHead(200, { "Content-Type": "text/html" }).end(PAGE));
  let geoclue = null;
  let run = null;
  try {
    const layout = options.pkg ? unpackPackage(options.pkg, scratch) : resolveAppLayout(options.app);
    checkLayout(layout);
    seedSession(dataDir);
    geoclue = await startService(scratch);
    await new Promise((listening) => server.listen(0, "127.0.0.1", listening));
    const args = ["--no-onboarding", "--ozone-platform=x11", ...(options.noSandbox ? ["--no-sandbox"] : [])];
    const launchedAt = Date.now();
    run = await launchArdia({ layout, dataDir, args, xvfb: !options.noXvfb, out: options.out, name: "location", env: { DBUS_SYSTEM_BUS_ADDRESS: geoclue.address } });
    const firstFrame = await waitForFirstFrame({ request: run.request, launchedAt, alive: () => run.alive("its first frame") });
    results.push(...firstFrame.lines);
    const answer = async (host, value) => {
      const origin = `http://${host}:${server.address().port}`;
      await run.request("sites.set", { origin, type: "location", value });
      const { tab } = await run.request("new_tab", { url: `${origin}/` });
      const deadline = Date.now() + 60_000;
      while (Date.now() < deadline) {
        run.alive("a page to get its position");
        geoclue.alive();
        const found = answerOf((await run.request("list_tabs")).find(({ id }) => id === tab)?.title);
        if (found) return found;
        await sleep(200);
      }
      throw new Error(`the page on ${host} got neither a position nor an error within 60 s`);
    };
    const blocked = await answer("localhost", "block");
    const heardOfBlocked = geoclue.calls.length;
    const { refused, problems, missingProvider } = judge({ allowed: await answer("127.0.0.1", "allow"), blocked, calls: geoclue.calls });
    geoclue.alive();
    if (heardOfBlocked) refused.push("GeoClue heard of the blocked page's request");
    if (refused.length) throw new Error(refused.join("; "));
    results.push("PASS  a blocked site was refused, and GeoClue never heard of it");
    if (problems.length && !(options.allowOldEngine && missingProvider)) throw new Error(problems.join("; "));
    results.push(problems.length ? `GAP   ${problems.join("; ")}. This engine was built before #12417 was fixed` : `PASS  an allowed site got ${POSITION} from GeoClue, at city and then exact accuracy`);
    await quitArdia(run);
    run = null;
    geoclue.alive();
    results.push("PASS  quit -> exited cleanly with code 0");
    return results;
  } catch (error) {
    results.push(`FAIL  ${error.message}`);
    throw error;
  } finally {
    await run?.stop();
    await geoclue?.stop();
    server.close();
    server.closeAllConnections();
    rmSync(scratch, { recursive: true, force: true });
    writeFileSync(join(options.out, "location-check.md"), ["### Linux location check", "```", ...results, "```", ""].join("\n"));
    writeFileSync(join(options.out, "results.json"), `${JSON.stringify({ results, calls: geoclue?.calls ?? [] }, null, 2)}\n`);
    results.forEach((line) => console.log(line));
  }
}

async function main() {
  let options;
  try {
    options = parseArgs(process.argv.slice(2));
  } catch (error) {
    console.error(`location-check.mjs: ${error.message}\n\n${USAGE}`);
    process.exitCode = 64;
    return;
  }
  if (options.help) return console.log(USAGE);
  await runCheck(options).catch((error) => {
    if (endSoon(1)) console.error(`location-check.mjs: ${error.message}`);
  });
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) await main();
