import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { closeSync, createReadStream, existsSync, mkdirSync, mkdtempSync, openSync, readFileSync, realpathSync, unlinkSync } from "node:fs";
import { isIP } from "node:net";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { binaryOf, devtools, launch, processInfo, processTable, withCleanup } from "../../lib/instance.mjs";
import { gpuiSeedSession, isGpuiApp } from "./gpui-driver.mjs";
import { CaptureRejected, rejectedExitCode, rejectionReport } from "./byte-ledger/capture-outcome.mjs";

const help = `Usage: node scripts/benchmarks/desktop/byte-ledger.mjs --app <scratch GPUI.app>
  --out <private scratch root> --interface <physical interface> --revision <app commit>
  [--url <https URL>] [--seconds <window, default 30>] [--net-log]

Launch a fresh hidden instance and print a JSON ledger of attributed IP bytes.
Omit --url for an about:blank startup. The capture runs tcpdump under a Perl
supervisor using noninteractive sudo. Use the Mac's active physical default
interface. The run requires at least 1 KiB of Chromium IP traffic each way.
--net-log saves Chromium's default network log in the scratch profile.
A capture whose HTTPS document is missing or unloaded, or that falls below that
traffic floor, exits ${rejectedExitCode} once its packets are attributed and the app
has exited. It prints only {"outcome":"rejected","reason":...} on standard output.
Every other failure exits 1.`;

const supervisor = `
my $pid = fork();
die "fork: $!" unless defined $pid;
if ($pid == 0) {
  close STDIN;
  exec @ARGV or die "exec: $!";
}
$SIG{ALRM} = sub { die "capture deadline exceeded\\n"; };
alarm 120;
eval { <STDIN> };
my $timed_out = $@;
kill 'INT', $pid;
$SIG{ALRM} = sub { kill 'KILL', $pid; };
alarm 5;
waitpid($pid, 0);
die $timed_out if $timed_out;
exit(($? & 127) ? 128 + ($? & 127) : $? >> 8);
`;

const empty = () => ({ sent: 0, received: 0, packets: 0 });
const bucketDuration = 5;
const add = (total, row) => {
  total.sent += row.sent;
  total.received += row.received;
  total.packets += row.packets;
};

function remoteEndpoint(line, direction) {
  const endpoints = /(?:^|\s)(\S+) > (\S+):(?:\s|$)/.exec(line);
  const side = direction === "out" ? 2 : 1;
  const endpoint = endpoints?.[side];
  if (!endpoint) return null;
  const bare = isIP(endpoint);
  if (!endpoint.includes("%") && bare) {
    const detail = line.slice(endpoints.index + endpoints[0].length);
    const ports = bare === 6 ? /(?:^|\s)(\d+) > (\d+):\s+(?:UDP|tcp)\b/.exec(detail) : null;
    return { address: endpoint, port: Number(ports?.[side]) || null };
  }
  const withPort = /^(.+)\.(\d+)$/.exec(endpoint);
  const address = (withPort?.[1] ?? endpoint).split("%")[0];
  return isIP(address) ? { address, port: Number(withPort?.[2]) || null } : null;
}

export function record(rows, line, window) {
  const packet = /^(\d+\.\d+) \(([^)]*)\) (.*)$/m.exec(line);
  if (!packet) return;
  const [, timestamp, meta, header] = packet;
  const at = Number(timestamp) * 1000;
  if (at < window.start || at >= window.end) return;
  const direction = /, (in|out)$/.exec(meta)?.[1];
  const pid = Number(/(?:^|, )proc (\d+)/.exec(meta)?.[1]);
  const effective = Number(/(?:^|, )eproc (\d+)/.exec(meta)?.[1]);
  if (!pid && !effective) return;
  const v6 = header.startsWith("IP6 (");
  const length = Number((v6 ? /^IP6 \(.*?payload length: (\d+)/ : /^IP \(.*?\blength (\d+)(?=[,)])/)
    .exec(header)?.[1]);
  const endpoint = remoteEndpoint(line, direction);
  const peer = endpoint?.address ?? null;
  const dns = endpoint?.port === 53;
  const offsetSeconds = Math.floor((at - window.start) / (bucketDuration * 1000)) * bucketDuration;
  const key = `${pid || 0},${effective || 0},${peer ?? ""},${dns},${offsetSeconds}`;
  const row = rows.get(key) ?? { pid, effective, peer, dns, offsetSeconds, last: at, ...empty(), unreadable: 0 };
  row.last = Math.max(row.last, at);
  rows.set(key, row);
  const emptyV6 = v6 && length === 0 && /next-header [^(]*\(59\)/.test(header);
  if (!direction || (!length && !emptyV6)) {
    row.unreadable++;
    return;
  }
  row[direction === "out" ? "sent" : "received"] += length + (v6 ? 40 : 0);
  row.packets++;
}

export async function collectPacketRows(lines, window) {
  const rows = new Map();
  let header;
  const flush = (continuation = "") => {
    if (header) record(rows, `${header}\n${continuation}`, window);
    header = undefined;
  };
  for await (const line of lines) {
    if (/^\d+\.\d+ /.test(line)) {
      flush();
      header = line;
    } else if (/^\s/.test(line)) flush(line);
  }
  flush();
  return rows;
}

async function capture(iface, data, signal) {
  const window = { start: Infinity, end: Infinity };
  const path = join(data, "packet-metadata.tmp");
  const output = openSync(path, "wx+", 0o600);
  unlinkSync(path);
  const child = spawn("/usr/bin/sudo", ["-n", "/usr/bin/perl", "-e", supervisor,
    "/usr/sbin/tcpdump", "-i", `pktap,${iface}`, "--immediate-mode", "-B", "8192", "-nnvqKl", "-tt", "-s", "256", "-k", "PD",
    "ip or ip6"], { stdio: ["pipe", output, "pipe"], env: { ...process.env, LC_ALL: "C" } });
  let stderr = "";
  let failure;
  let exited = false;
  child.stderr.setEncoding("utf8").on("data", (chunk) => { stderr += chunk; });
  child.on("error", (error) => { failure = error; });
  child.stdin.on("error", (error) => { failure ??= error; });
  const closed = new Promise((resolve) => child.once("close", (code) => {
    exited = true;
    resolve(code);
  }));
  const stop = async () => {
    child.stdin.end();
    return closed;
  };
  try {
    const deadline = Date.now() + 5000;
    while (!exited && !stderr.includes("listening on") && Date.now() < deadline) await delay(25, undefined, { signal });
    if (exited || !stderr.includes("listening on")) throw new Error(`tcpdump did not start: ${failure ?? stderr.trim()}`);
  } catch (error) {
    try { await stop(); } finally { closeSync(output); }
    throw error;
  }
  return {
    begin(start, seconds) {
      window.start = start;
      window.end = window.start + seconds * 1000;
      return window.end;
    },
    async finish() {
      return withCleanup(async () => {
        const kernelDrops = requireCleanTcpdumpExit(await stop(), stderr, failure);
        const input = createReadStream(path, { fd: output, start: 0, autoClose: false });
        const rows = await collectPacketRows(createInterface({ input }), window);
        return { kernelDrops, rows };
      }, () => closeSync(output));
    },
  };
}

export function requireCleanTcpdumpExit(code, stderr, failure) {
  const kernelDrops = Number(/^(\d+) packets dropped by kernel$/m.exec(stderr)?.[1]);
  if (failure || code !== 0 || kernelDrops !== 0) {
    throw new Error(`tcpdump did not finish cleanly with zero kernel drops: ${failure ?? stderr.trim()}`);
  }
  return kernelDrops;
}

function processes() {
  const table = processTable(["pid", "ppid", "command"]);
  if (table.status !== 0) throw new Error("ps could not list the benchmark's processes");
  return table.stdout.split("\n").map((line) => /^\s*(\d+)\s+(\d+)\s+(.*)$/.exec(line)).filter(Boolean)
    .map(([, pid, parent, args]) => ({ pid: Number(pid), parent: Number(parent), args }));
}

export function observeHelpers(rows, command, helperPrefix, helpers, otherPids, now) {
  const app = rows.find(({ args }) => args === command);
  const visible = new Set(rows.filter(({ parent, args }) => parent === app?.pid && args.startsWith(helperPrefix)).map(({ pid }) => pid));
  const activePids = new Set(rows.map(({ pid }) => pid));
  if (otherPids.has(app?.pid)) throw new Error(`App PID ${app.pid} was observed on another process during the run`);
  for (const [pid, seen] of helpers) {
    if (!activePids.has(pid)) {
      seen.until = seen.last;
      continue;
    }
    if (!visible.has(pid)) throw new Error(`Helper PID ${pid} was observed on another process during the run`);
    if (seen.until !== Infinity) throw new Error(`Helper PID ${pid} reappeared after leaving the process table`);
    seen.last = now;
  }
  for (const pid of visible) {
    if (helpers.has(pid)) continue;
    if (otherPids.has(pid)) throw new Error(`Helper PID ${pid} was observed on another process during the run`);
    helpers.set(pid, { last: now, until: Infinity });
  }
  for (const pid of activePids) if (pid !== app?.pid && !visible.has(pid)) otherPids.add(pid);
}

export function ledger(rows, pid, helpers) {
  const processes = { app: empty(), chromiumHelpers: empty() };
  const peers = new Map();
  const buckets = new Map();
  const viaEffectivePid = empty();
  const dnsPort53 = { ...empty(), viaEffectivePid: empty() };
  for (const row of rows.values()) {
    const owner = [row.effective, row.pid].find((id) => id === pid || helpers.has(id));
    if (!owner) continue;
    if (row.unreadable) throw new Error(`Could not read ${row.unreadable} attributed IP packet headers`);
    if (row.last > (helpers.get(owner)?.until ?? Infinity)) throw new Error(`Packet arrived after the last verified process sample for helper PID ${owner}`);
    add(owner === pid ? processes.app : processes.chromiumHelpers, row);
    const delegated = owner === row.effective && row.pid && row.pid !== owner;
    if (delegated) add(viaEffectivePid, row);
    if (row.dns) {
      add(dnsPort53, row);
      if (delegated) add(dnsPort53.viaEffectivePid, row);
    }
    const peer = peers.get(row.peer) ?? { address: row.peer, ...empty() };
    peers.set(row.peer, peer);
    add(peer, row);
    const bucket = buckets.get(row.offsetSeconds) ?? { offsetSeconds: row.offsetSeconds, ...empty() };
    buckets.set(row.offsetSeconds, bucket);
    add(bucket, row);
  }
  const total = empty();
  for (const row of Object.values(processes)) add(total, row);
  return {
    processes, total, viaEffectivePid, dnsPort53,
    peers: [...peers.values()].sort((a, b) => b.received - a.received || b.sent - a.sent),
    timeBuckets: [...buckets.values()].sort((a, b) => a.offsetSeconds - b.offsetSeconds),
  };
}

export function requireOnlineCapture(chromium) {
  if (chromium.sent < 1024 || chromium.received < 1024) {
    throw new CaptureRejected("insufficient-traffic", "The capture needs at least 1 KiB of Chromium IP traffic in each direction");
  }
}

export function summarizeNetLog(log, start, end) {
  const types = log.constants.logEventTypes;
  const offset = Number(log.constants.timeTickOffset);
  if (!Number.isFinite(offset) || !Number.isInteger(types.URL_REQUEST_START_JOB)
    || !Number.isInteger(types.URL_REQUEST_JOB_BYTES_READ)) throw new Error("Unrecognized Chromium NetLog format");
  const requests = new Map();
  const hosts = new Map();
  for (const { type, time, source, params } of log.events) {
    if (type === types.URL_REQUEST_START_JOB && typeof params?.url === "string") {
      const hostname = URL.canParse(params.url) ? new URL(params.url).hostname : "";
      if (hostname) requests.set(source.id, { hostname, initiator: params.initiator ?? null });
      else requests.delete(source.id);
    }
    if (type !== types.URL_REQUEST_JOB_BYTES_READ) continue;
    const at = offset + Number(time);
    const request = requests.get(source.id);
    if (!Number.isFinite(at) || at < start || at >= end || !request?.hostname || !Number.isSafeInteger(params?.byte_count) || params.byte_count <= 0) continue;
    const key = JSON.stringify([request.hostname, request.initiator]);
    const row = hosts.get(key) ?? { ...request, received: 0 };
    row.received += params.byte_count;
    hosts.set(key, row);
  }
  return [...hosts.values()].sort((a, b) => b.received - a.received);
}

async function verifyPage(instance, url, end) {
  const response = await fetch(`http://127.0.0.1:${instance.port}/json/list`, { signal: AbortSignal.timeout(1000) });
  const target = (await response.json()).find((target) => target.type === "page" && target.url === url);
  if (!target) return new CaptureRejected("document-not-found", "The HTTPS document did not reach the supplied URL");
  const page = await devtools(target, { connectTimeout: 1000 });
  try {
    const loaded = await page.eval(`(() => {
      const nav = performance.getEntriesByType("navigation")[0];
      return nav?.responseStatus >= 200 && nav.responseStatus < 300 && nav.loadEventEnd > 0
        ? performance.timeOrigin + nav.loadEventEnd : null;
    })()`, { timeout: 1000 });
    return !loaded || loaded >= end
      ? new CaptureRejected("document-not-loaded", "The HTTPS document did not finish loading in the capture window") : null;
  } finally { page.close(); }
}

async function exited(pid, ms) {
  for (const end = Date.now() + ms; ; await delay(50)) {
    try { process.kill(pid, 0); } catch (error) {
      if (error.code === "ESRCH") return true;
      throw error;
    }
    if (Date.now() >= end) return false;
  }
}

export async function stopOwnedApp(pid, command, { grace = 2000, wait = 5000 } = {}) {
  const send = (signal) => {
    if (processInfo(pid)?.command !== command) return;
    try { process.kill(pid, signal); } catch (error) { if (error.code !== "ESRCH") throw error; }
  };
  if (await exited(pid, 0)) return;
  send("SIGTERM");
  if (await exited(pid, grace)) return;
  send("SIGKILL");
  if (!(await exited(pid, wait))) throw new Error(`The app (pid ${pid}) did not exit`);
}

async function stopPendingApp(command) {
  const app = processes().find(({ args }) => args === command);
  if (app) await stopOwnedApp(app.pid, command);
}

async function sha256(path) {
  const hash = createHash("sha256");
  for await (const bytes of createReadStream(path)) hash.update(bytes);
  return hash.digest("hex");
}

async function identity(app, binary, chromiumBinary, revision) {
  const read = (tool, args) => execFileSync(tool, args, { encoding: "utf8" }).trim();
  const plist = (key) => read("/usr/bin/plutil", ["-extract", key, "raw", join(app, "Contents/Info.plist")]);
  const [binarySha256, chromiumSha256, scriptSha256] = await Promise.all([
    sha256(binary), sha256(chromiumBinary), sha256(fileURLToPath(import.meta.url)),
  ]);
  return {
    benchmark: { scriptSha256 },
    build: {
      version: plist("CFBundleShortVersionString"), number: plist("CFBundleVersion"),
      reportedSourceRevision: revision, binarySha256, chromiumSha256,
    },
    host: {
      model: read("/usr/sbin/sysctl", ["-n", "hw.model"]),
      chip: read("/usr/sbin/sysctl", ["-n", "machdep.cpu.brand_string"]), arch: process.arch,
      macOS: read("/usr/bin/sw_vers", ["-productVersion"]), osBuild: read("/usr/bin/sw_vers", ["-buildVersion"]),
    },
  };
}

async function main() {
  const { values } = parseArgs({ options: {
    app: { type: "string" }, out: { type: "string" }, interface: { type: "string" },
    revision: { type: "string" }, url: { type: "string", default: "about:blank" },
    seconds: { type: "string", default: "30" }, "net-log": { type: "boolean" }, help: { type: "boolean", short: "h" },
  } });
  if (values.help) return console.log(help);
  const seconds = Number(values.seconds);
  if (!values.app || !values.out || !/^en\d+$/.test(values.interface ?? "") ||
      !/^[\da-f]{40}$/.test(values.revision ?? "") || !Number.isInteger(seconds) || seconds < 5 || seconds > 60) {
    throw new Error(help);
  }
  const page = new URL(values.url);
  if (page.href !== "about:blank" && (page.protocol !== "https:" || page.username || page.password)) {
    throw new Error("Use about:blank or an HTTPS URL without credentials");
  }
  const app = realpathSync(values.app);
  if (process.platform !== "darwin" || app.startsWith("/Applications/") || !isGpuiApp(app)) {
    throw new Error("Pass a scratch macOS GPUI bundle");
  }
  let link;
  try {
    link = execFileSync("/sbin/ifconfig", [values.interface], { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
  } catch (error) {
    throw new Error(`Could not inspect ${values.interface}: ${error.stderr?.trim() || error.message}`);
  }
  if (!/^\s*status: active$/m.test(link)) throw new Error(`Interface ${values.interface} is inactive`);
  const route = execFileSync("/sbin/route", ["-n", "get", "default"], { encoding: "utf8" });
  const egress = /^\s*interface:\s+(\S+)\s*$/m.exec(route)?.[1];
  if (egress !== values.interface) throw new Error(`The default route must use ${values.interface} (found ${egress ?? "no interface"})`);
  mkdirSync(values.out, { recursive: true, mode: 0o700 });
  const data = mkdtempSync(join(realpathSync(values.out), "ledger-"));
  const signal = new AbortController();
  for (const name of ["SIGINT", "SIGTERM"]) process.on(name, () => signal.abort());
  const binary = binaryOf(app);
  const chromiumBinary = join(app, "Contents/Frameworks/Chromium Framework.framework/Chromium Framework");
  const provenance = await identity(app, binary, chromiumBinary, values.revision);
  const tcpdumpVersion = execFileSync("/usr/sbin/tcpdump", ["--version"], { encoding: "utf8" }).split("\n")[0];

  const helpers = new Map();
  const otherPids = new Set();
  const helperPrefix = `${app}/Contents/Frameworks/Chromium Framework.framework/`;
  const netLog = values["net-log"] ? join(data, "chromium-net-log.json") : undefined;
  const args = [`--data-dir=${data}`];
  if (netLog) args.push(`--log-net-log=${netLog}`);
  const command = [binary, ...args].join(" ");
  const sample = () => {
    const sampledAt = Date.now();
    observeHelpers(processes(), command, helperPrefix, helpers, otherPids, sampledAt);
  };
  const tap = await capture(values.interface, data, signal.signal);
  let instance;
  let started;
  let end;
  let result;
  let documentRejection = null;
  await withCleanup(async () => {
    await withCleanup(async () => {
      sample();
      instance = await launch(app, { data, cast: true, js: "none", ready: false, onboarded: true,
        env: { ARDIACORE_FRAMEWORK: chromiumBinary },
        args, session: gpuiSeedSession(page.href), startTimeout: seconds * 1000,
        beforeOpen(start) {
          signal.signal.throwIfAborted();
          started = start;
          end = tap.begin(start, seconds);
        },
        track() {
          signal.signal.throwIfAborted();
          sample();
        },
        teardown() { return stopPendingApp(command); } });
      while (Date.now() < end) {
        sample();
        await delay(Math.max(0, Math.min(250, end - Date.now())), undefined, { signal: signal.signal });
      }
      await delay(250, undefined, { signal: signal.signal });
      sample();
      if (!helpers.size || !instance.stillOwned()) throw new Error(`The Chromium instance did not run through the capture window: ${instance.log}`);
    }, async () => { result = await tap.finish(); });
    if (page.protocol === "https:") documentRejection = await verifyPage(instance, page.href, end);
  }, async () => {
    if (!instance) return stopPendingApp(command);
    await withCleanup(() => instance.quit(), () => stopOwnedApp(instance.pid, command));
  });
  signal.signal.throwIfAborted();
  const totals = ledger(result.rows, instance.pid, helpers);
  if (documentRejection) throw documentRejection;
  requireOnlineCapture(totals.processes.chromiumHelpers);
  const httpReceived = netLog ? summarizeNetLog(JSON.parse(readFileSync(netLog, "utf8")), started, end) : undefined;
  console.log(JSON.stringify({ ...provenance, startedAt: new Date(started).toISOString(),
    url: page.href, interface: values.interface, seconds, capture: { tcpdumpVersion, kernelDrops: result.kernelDrops, netLog }, ...totals, httpReceived }, null, 2));
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    console.error(error.message);
    if (error instanceof CaptureRejected) {
      process.stdout.write(rejectionReport(error));
      process.exitCode = rejectedExitCode;
    } else process.exitCode = 1;
  });
}
