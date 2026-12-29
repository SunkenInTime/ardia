import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { withCleanup } from "../../lib/instance.mjs";
import { collectPacketRows, ledger, observeHelpers, record, requireCleanTcpdumpExit, requireOnlineCapture, stopOwnedApp,
  summarizeNetLog } from "./byte-ledger.mjs";
import { buildRecords, mirrorEncoding, publicResponseHeaders } from "./byte-ledger/build-ledger-records.mjs";
import { CaptureRejected, parseRejection, rejectedExitCode, rejectionReport } from "./byte-ledger/capture-outcome.mjs";
import { matchedPairAccounting } from "./byte-ledger/compare-matched-ledger.mjs";
import { runSeries } from "./byte-ledger/run-pairs.mjs";
import { UBO_ID } from "./ubo-cache.mjs";

const rejectedAs = (reason, message) => (error) => {
  assert(error instanceof CaptureRejected);
  assert.equal(error.reason, reason);
  assert.match(error.message, message);
  return true;
};
const fatal = (message) => (error) => !(error instanceof CaptureRejected) && message.test(error.message);

const window = { start: 500, end: 2000 };
const active = new Map([[42, { last: 1000, until: Infinity }]]);

test("matches complete successful URLhaus bodies with a known encoding", () => {
  const classify = (status, ...headers) =>
    mirrorEncoding([{ status, bytes: 100, header: publicResponseHeaders(["content-length: 100", ...headers]) }]);

  assert.equal(classify(200), "identity");
  assert.equal(classify(200, "content-encoding: gzip"), "gzip");
  assert.equal(classify(200, "content-encoding: gzip, br"), "unclassified");
  assert.equal(classify(503, "content-encoding: gzip"), "unclassified");
  assert.equal(mirrorEncoding([{ status: 200, bytes: 100,
    header: ["content-length: 100", "content-encoding: gzip", "content-encoding: br"] }]), "unclassified");
  assert.equal(mirrorEncoding([{ bytes: 100, header: ["HTTP/2 206", "content-length: 100", "content-encoding: gzip"] }],
    { legacy: true }), "unclassified");
});

test("joins Apple tcpdump lines and counts IPv4, IPv6 and port-53 bytes in the window", async () => {
  const rows = await collectPacketRows([
    "0.500000 (proc 42, out) IP (tos 0x0, length 28, options (NOP,NOP))",
    "    192.0.2.1.3000 > 198.51.100.1.443: Flags [S]",
    "1.100000 (proc 240, eproc 42, in) IP6 (hlim 64, next-header UDP (17) payload length: 20) 2001:db8::2.53 > 2001:db8::1.3000: UDP, length 12",
    "1.200000 (proc 42, in) IP6 (hlim 64, next-header none (59) payload length: 0)",
    "1.250000 (proc 42, out) IP6 (hlim 64, next-header HBH (0) payload length: 28) 2001:db8::1 > 2001:db8::2: HBH (padn) 3000 > 53: UDP, length 12",
    "5.499000 (proc 42, out) IP (tos 0x0, length 80) 192.0.2.1.3000 > 198.51.100.1.443: Flags [S]",
    "5.500000 (proc 42, in) IP (tos 0x0, length 40) 198.51.100.1.443 > 192.0.2.1.3000: Flags [.]",
    "5.600000 (proc 2, in) IP (tos 0x0, length 100)",
    "6.000000 (proc 42, out) IP (tos 0x0, length 90)",
  ], { start: window.start, end: 6000 });
  const result = ledger(rows, 4, active);
  assert.deepEqual(result.total, { sent: 176, received: 140, packets: 6 });
  assert.deepEqual(result.timeBuckets, [
    { offsetSeconds: 0, sent: 176, received: 100, packets: 5 },
    { offsetSeconds: 5, sent: 0, received: 40, packets: 1 },
  ]);
  assert.deepEqual(result.viaEffectivePid, { sent: 0, received: 60, packets: 1 });
  assert.deepEqual(result.dnsPort53, { sent: 68, received: 60, packets: 2, viaEffectivePid: result.viaEffectivePid });
  assert.deepEqual(result.peers, [
    { address: "2001:db8::2", sent: 68, received: 60, packets: 2 },
    { address: "198.51.100.1", sent: 108, received: 40, packets: 3 },
    { address: null, sent: 0, received: 40, packets: 1 },
  ]);
  record(rows, "1.300000 (proc 42) IP (tos 0x0, length 60)", window);
  record(rows, "1.400000 (proc 42, out) IP bad-len 0", window);
  assert.throws(() => ledger(rows, 4, active), fatal(/Could not read 2 attributed IP packet headers/));
});

test("fails on any tcpdump error, nonzero exit or dropped packet", () => {
  const clean = "listening on pktap\n12 packets captured\n0 packets dropped by kernel\n";
  assert.equal(requireCleanTcpdumpExit(0, clean, undefined), 0);
  for (const [code, stderr, failure] of [[0, clean, new Error("write EPIPE")], [1, clean, undefined],
    [0, clean.replace("0 packets dropped", "3 packets dropped"), undefined], [0, "listening on pktap\n", undefined]]) {
    assert.throws(() => requireCleanTcpdumpExit(code, stderr, failure), fatal(/tcpdump did not finish cleanly/));
  }
});

test("fails on packets beyond a helper's last sample, unreadable packets and PID reuse", () => {
  const helpers = new Map();
  const otherPids = new Set();
  const app = { pid: 4, parent: 1, args: "/scratch/ardia --data-dir=/tmp/profile" };
  const chromium = { pid: 42, parent: 4, args: "/scratch/framework/helper" };
  observeHelpers([app, chromium], app.args, "/scratch/framework/", helpers, otherPids, 1000);
  const rows = new Map();
  record(rows, "0.900000 (proc 42, out) IP (tos 0x0, length 64)", window);
  record(rows, "0.950000 (proc 42, in) IP (tos 0x0, length 60)", window);
  observeHelpers([app], app.args, "/scratch/framework/", helpers, otherPids, 1250);
  assert.deepEqual(ledger(rows, 4, helpers).total, { sent: 64, received: 60, packets: 2 });
  record(rows, "1.100000 (proc 42, out) IP (tos 0x0, length 52)", window);
  assert.throws(() => ledger(rows, 4, helpers), fatal(/after the last verified process sample/));
  record(rows, "1.100000 (proc 42, out) IP bad-len 0", window);
  assert.throws(() => ledger(rows, 4, helpers), fatal(/Could not read 1 attributed IP packet headers/));

  const unrelated = { pid: 77, parent: 1, args: "/some/unrelated/process" };
  assert.throws(() => observeHelpers([app, { ...unrelated, pid: 42 }], app.args,
    "/scratch/framework/", helpers, otherPids, 1300), fatal(/Helper PID 42 was observed on another process/));
  assert.throws(() => observeHelpers([app, chromium], app.args,
    "/scratch/framework/", helpers, otherPids, 1300), fatal(/Helper PID 42 reappeared/));
  observeHelpers([app, unrelated], app.args, "/scratch/framework/", helpers, otherPids, 1300);
  assert.throws(() => observeHelpers([app, { ...chromium, pid: 77 }], app.args,
    "/scratch/framework/", helpers, otherPids, 1400), fatal(/Helper PID 77 was observed on another process/));
  assert.throws(() => observeHelpers([{ ...app, pid: 77 }], app.args,
    "/scratch/framework/", helpers, otherPids, 1400), fatal(/App PID 77 was observed on another process/));
});

test("rejects captures that saw only a packet or a handshake", () => {
  const rows = new Map();
  record(rows, "0.900000 (proc 42, out) IP (tos 0x0, length 64)", window);
  const traffic = () => ledger(rows, 4, active).processes.chromiumHelpers;
  assert.throws(() => requireOnlineCapture(traffic()), rejectedAs("insufficient-traffic", /at least 1 KiB/));
  record(rows, "0.950000 (proc 42, in) IP (tos 0x0, length 60)", window);
  assert.throws(() => requireOnlineCapture(traffic()), /at least 1 KiB/);
  assert.doesNotThrow(() => requireOnlineCapture({ sent: 1024, received: 1024 }));
});

test("reports the benchmark error when capture cleanup also fails", async () => {
  const launch = new Error("app did not start");
  const stop = new Error("tcpdump dropped packets");
  await assert.rejects(withCleanup(async () => { throw launch; }, async () => { throw stop; }), (error) => {
    assert.deepEqual(error.errors, [launch, stop]);
    assert.match(error.message, /^app did not start\nCleanup failed: tcpdump dropped packets$/);
    return true;
  });
  await assert.rejects(withCleanup(() => Promise.reject(undefined), () => Promise.reject(null)), (error) => {
    assert(error instanceof AggregateError);
    assert.deepEqual(error.errors, [undefined, null]);
    assert.equal(error.message, "undefined\nCleanup failed: null");
    return true;
  });
});

test("attributes in-window NetLog reads after a redirect to the new host", () => {
  const initiator = "chrome-extension://fixture";
  const event = (type, time, params) => ({ type, time: String(time), params, source: { id: 13 } });
  const log = {
    constants: { timeTickOffset: "1000", logEventTypes: { URL_REQUEST_START_JOB: 1, URL_REQUEST_JOB_BYTES_READ: 2 } },
    events: [event(1, 10, { url: "https://before.example/", initiator }),
      event(2, 20, { byte_count: 250 }), event(1, 30, { url: "https://after.example/", initiator }),
      event(1, 32, { url: "https://bad.example:65536/", initiator }),
      event(2, 33, { byte_count: 8192 }), event(1, 35, { url: "https://after.example/", initiator }),
      event(2, 40, { byte_count: 1024 }), event(2, 50, { byte_count: 512 })],
  };
  assert.deepEqual(summarizeNetLog(log, 1021, 1050), [{ hostname: "after.example", initiator, received: 1024 }]);
});

test("accepts only one canonical rejection report with a known reason", () => {
  const report = rejectionReport(new CaptureRejected("document-not-loaded", "page /Users/someone/secret"));
  assert.equal(report, '{"outcome":"rejected","reason":"document-not-loaded"}\n');
  assert.equal(parseRejection(report), "document-not-loaded");
  for (const text of ["", "null", "[]", '{"outcome":"rejected"}\n', '{"outcome":"rejected","reason":"crashed"}\n',
    '{"outcome":"accepted","reason":"document-not-loaded"}\n', '{"outcome":"rejected","reason":"document-not-loaded","detail":"x"}\n',
    '{"outcome":"rejected","reason":"document-not-loaded"}', '{"reason":"document-not-loaded","outcome":"rejected"}\n',
    '{"outcome":"rejected", "reason":"document-not-loaded"}\n', '{"outcome":"rejected","reason":"document-not-loaded"}\n{}',
    '{"outcome":"rejected","reason":"kernel-drops","reason":"document-not-loaded"}\n',
    '{"outcome":"rejected","outcome":"rejected","reason":"document-not-loaded"}\n',
    ...["kernel-drops", "late-helper-packet", "pid-reuse"].map((reason) => `{"outcome":"rejected","reason":"${reason}"}\n`)]) {
    assert.equal(parseRejection(text), null, text);
  }
  for (const reason of ["crashed", "kernel-drops", "late-helper-packet", "pid-reuse"]) {
    assert.throws(() => new CaptureRejected(reason, "x"), TypeError);
  }
});

test("stops only the owned app and waits until it has exited", async (t) => {
  const start = async (script) => {
    const child = spawn(process.execPath, ["-e", script], { stdio: ["ignore", "pipe", "ignore"] });
    const closed = once(child, "close");
    t.after(async () => {
      if (child.exitCode === null && child.signalCode === null) child.kill("SIGKILL");
      await closed;
    });
    await Promise.race([once(child.stdout, "data"), closed.then(() => { throw new Error("Fixture exited before readiness"); })]);
    const command = `${process.execPath} -e ${script}`;
    return { child, command, closed };
  };
  const ready = "process.stdout.write('ready'); setInterval(() => {}, 1000)";
  const plain = await start(ready);
  await stopOwnedApp(plain.child.pid, plain.command, { grace: 2000, wait: 2000 });
  assert.equal(plain.child.signalCode, "SIGTERM");
  await plain.closed;

  const stubborn = await start(`process.on('SIGTERM', () => {}); ${ready}`);
  await stopOwnedApp(stubborn.child.pid, stubborn.command, { grace: 200, wait: 2000 });
  assert.equal(stubborn.child.signalCode, "SIGKILL");
  await stubborn.closed;

  const replacement = await start(ready);
  await assert.rejects(stopOwnedApp(replacement.child.pid, "/scratch/ardia --data-dir=/tmp/profile", { grace: 100, wait: 100 }),
    { message: `The app (pid ${replacement.child.pid}) did not exit` });
  assert.equal(replacement.child.exitCode, null);
  assert.equal(replacement.child.signalCode, null);
  replacement.child.kill("SIGKILL");
  await replacement.closed;
  await stopOwnedApp(replacement.child.pid, "/scratch/ardia --data-dir=/tmp/profile", { grace: 0, wait: 0 });
});

const scratch = mkdtempSync(join(tmpdir(), "byte-ledger-test-"));
after(() => rmSync(scratch, { recursive: true, force: true }));
const types = { URL_REQUEST_START_JOB: 1, URL_REQUEST_JOB_BYTES_READ: 2, HTTP_TRANSACTION_READ_RESPONSE_HEADERS: 3 };
const urlhausURL = "https://curbengh.github.io/malware-filter/urlhaus-filter-vivaldi-online.txt";
const pageURL = "https://raw.githubusercontent.com/ardia-browser/ardia/0123/Cargo.lock";
const privateURL = "https://intranet.private.example/secret/path?token=abc";
const counts = (sent, received, packets) => ({ sent, received, packets });

function rawCapture(index, url) {
  const startedAt = new Date(Date.UTC(2026, 11, 4, 0, index)).toISOString();
  const offset = Date.parse(startedAt);
  const event = (type, time, id, params) => ({ type, time: String(time), source: { id, type: 1 }, params });
  const events = [
    event(1, 100, 1, { url: urlhausURL, initiator: `chrome-extension://${UBO_ID}` }),
    event(3, 150, 1, { headers: ["HTTP/1.1 200 OK", "content-length: 3000", "content-encoding: gzip", "set-cookie: session=secret"] }),
    event(2, 200, 1, { byte_count: 1000 }), event(2, 300, 1, { byte_count: 2000 }),
    event(1, 400, 2, { url: privateURL, initiator: "https://intranet.private.example/" }),
    event(2, 500, 2, { byte_count: 500 }),
  ];
  if (url !== "about:blank") events.push(event(1, 600, 3, { url, initiator: null }), event(2, 700, 3, { byte_count: 700 }));
  const httpBytes = url === "about:blank" ? 3500 : 4200;
  const received = httpBytes + 1000 + index;
  const peers = [{ address: "198.51.100.7", ...counts(4000, received - 100, 40) }, { address: null, ...counts(96, 100, 2) }];
  return {
    netLog: { constants: { logEventTypes: types, timeTickOffset: String(offset) }, events },
    report: {
      benchmark: { scriptSha256: "a".repeat(64) },
      build: { version: "0.3.0", number: "1", reportedSourceRevision: "b".repeat(40), binarySha256: "c".repeat(64), chromiumSha256: "d".repeat(64) },
      host: { model: "Mac18,5", chip: "Apple M6", arch: "arm64", macOS: "27.0.1", osBuild: "26A434" },
      startedAt, url, interface: "en1", seconds: 30,
      capture: { tcpdumpVersion: "tcpdump version 4.99.1", kernelDrops: 0, netLog: null },
      processes: { app: counts(0, 0, 0), chromiumHelpers: counts(4096, received, 42) }, total: counts(4096, received, 42),
      viaEffectivePid: counts(0, 0, 0), dnsPort53: { ...counts(0, 0, 0), viaEffectivePid: counts(0, 0, 0) },
      peers, timeBuckets: [{ offsetSeconds: 0, ...counts(4096, received, 42) }],
      httpReceived: [{ hostname: "fixture", initiator: null, received: httpBytes }],
    },
  };
}

const fakeDriver = `
import { appendFileSync, existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { parseArgs } from "node:util";
const { values } = parseArgs({ options: { app: { type: "string" }, out: { type: "string" }, interface: { type: "string" },
  revision: { type: "string" }, seconds: { type: "string" }, url: { type: "string" }, "net-log": { type: "boolean" } } });
const plan = JSON.parse(readFileSync(values.app, "utf8"));
const calls = join(dirname(values.app), "calls");
const index = existsSync(calls) ? readFileSync(calls, "utf8").split("\\n").filter(Boolean).length : 0;
appendFileSync(calls, (values.url ?? "about:blank") + "\\n");
const step = plan[index];
if (step.stderr) process.stderr.write(step.stderr);
if (step.hang) {
  writeFileSync(step.hang + ".partial", String(process.pid));
  renameSync(step.hang + ".partial", step.hang);
  setInterval(() => {}, 1000);
} else if (step.exit !== undefined) {
  process.stdout.write(step.stdout ?? "");
  process.exitCode = step.exit;
} else {
  const profile = join(values.out, "ledger-" + index);
  mkdirSync(profile);
  const netLog = join(profile, "chromium-net-log.json");
  writeFileSync(netLog, JSON.stringify(step.netLog));
  process.stdout.write(JSON.stringify({ ...step.report, capture: { ...step.report.capture, netLog } }));
}
`;

function series(plan, pairs) {
  const root = mkdtempSync(join(scratch, "series-"));
  const driver = join(root, "fake-driver.mjs");
  const app = join(root, "plan.json");
  writeFileSync(driver, fakeDriver);
  writeFileSync(app, JSON.stringify(plan));
  const out = join(root, "out");
  const options = { out, app, interface: "en1", revision: "b".repeat(40), url: pageURL, pairs, seconds: 30 };
  const calls = () => readFileSync(join(root, "calls"), "utf8").trimEnd().split("\n");
  const seriesDir = () => join(out, readdirSync(out).find((name) => name.startsWith("byte-ledger-series.")));
  return { root, options, driver, calls, seriesDir };
}

const ok = (index, url) => rawCapture(index, url);
const reject = (reason) => ({ exit: rejectedExitCode, stdout: rejectionReport({ reason }) });

test("series keeps accepted pairs, reports rejected ones, and publishes redacted replayable evidence", async () => {
  const plan = [ok(0, "about:blank"), ok(1, pageURL), ok(2, "about:blank"), reject("document-not-loaded"),
    reject("insufficient-traffic"), ok(5, "about:blank"), ok(6, pageURL)];
  const fixture = series(plan, 4);
  const lines = [];
  const result = await runSeries(fixture.options, { driver: fixture.driver, log: (line) => lines.push(line) });
  assert.deepEqual(fixture.calls(), ["about:blank", pageURL, "about:blank", pageURL, "about:blank", "about:blank", pageURL]);
  const outcome = JSON.parse(readFileSync(join(result.share, "series.json"), "utf8"));
  assert.deepEqual(outcome, { attemptedPairs: 4, minimumAcceptedPairs: 1, acceptedPairs: 2, rejectedPairs: 2, mirrorMatchedPairs: 2, accepted: [1, 4],
    rejected: [{ pair: 2, scenario: "site", reason: "document-not-loaded" }, { pair: 3, scenario: "blank", reason: "insufficient-traffic" }] });
  assert(lines.includes("Rejected pair 3 of 4: blank insufficient-traffic"));

  const shared = (dir) => readdirSync(dir, { withFileTypes: true }).flatMap((entry) =>
    entry.isDirectory() ? shared(join(dir, entry.name)) : [join(dir, entry.name)]);
  const files = shared(result.share);
  assert.deepEqual(files.map((path) => path.slice(result.share.length + 1)).sort(), ["captures.jsonl",
    "netlog/primary/blank-1.netlog.json", "netlog/primary/blank-4.netlog.json", "netlog/primary/site-1.netlog.json",
    "netlog/primary/site-4.netlog.json", "pair-accounting.json", "runs.jsonl", "series.json"]);
  for (const path of files) {
    const text = readFileSync(path, "utf8");
    for (const secret of ["private.example", "secret", "token", "set-cookie", "198.51.100.7", fixture.root, pageURL]) {
      assert(!text.includes(secret), `${path} leaks ${secret}`);
    }
  }
  const siteLog = readFileSync(join(result.share, "netlog/primary/site-1.netlog.json"), "utf8");
  assert(siteLog.includes("https://host-1.invalid/"));
  assert(siteLog.includes(urlhausURL));

  const records = buildRecords(join(result.share, "captures.jsonl"));
  assert.equal(readFileSync(join(result.share, "runs.jsonl"), "utf8"), records.map((row) => `${JSON.stringify(row)}\n`).join(""));
  assert.deepEqual(records.map(({ scenario, run, mirror, target }) => [scenario, run, mirror, target]),
    [["blank", 1, "gzip", null], ["site", 1, "gzip", 1], ["blank", 4, "gzip", null], ["site", 4, "gzip", 1]]);
  assert.deepEqual(records[1].urlhaus, [{ host: "curbengh.github.io", bytes: 3000, header: ["content-length: 3000", "content-encoding: gzip"], status: 200, lastReadMs: 300 }]);
  assert.deepEqual(records[1].netLogTiming.map(({ category, first30 }) => [category, first30]),
    [["uBlock Origin", 3000], ["other", 500], ["HTTPS document", 700]]);
  const accounting = matchedPairAccounting(records);
  assert.deepEqual(JSON.parse(readFileSync(join(result.share, "pair-accounting.json"), "utf8")), accounting);
  assert.deepEqual([accounting.count, accounting.minimum, accounting.maximum], [2, 701, 701]);
  assert.deepEqual(accounting.delta, { ip: 1402, responses: 1400, remaining: 2, siteResponses: 1400, uBlockResponses: 0 });
  const partial = records.map((row) => ({ ...row, urlhaus: row.urlhaus.map((response) => ({ ...response, status: 206 })) }));
  assert.throws(() => matchedPairAccounting(partial), /Record 1 stores mirror gzip but its URLhaus response does not match it/);
  const relabelled = records.map((row, index) => index === 2 ? { ...row, host: "Mini" } : row);
  assert.throws(() => matchedPairAccounting(relabelled), /Record 3 does not use the current schema\. Pass --legacy/);
  assert.throws(() => matchedPairAccounting(records.map((row) => ({ ...row, host: "Mini" })), { legacy: true }),
    /Record 1 does not use the legacy schema$/);
  const privateDir = join(result.series, "private");
  assert.deepEqual(readdirSync(privateDir).filter((name) => name.startsWith("attempt-")).sort(),
    ["attempt-blank-2.json", "attempt-blank-3.json", "attempt-site-2.json"]);
});

test("series stops without publishing on a failed, malformed or all-rejected capture", async () => {
  const cases = [
    [[{ exit: 0, stdout: "{}" }, reject("document-not-loaded"), ok(2, "about:blank"), ok(3, pageURL)], 2,
      /^The pair 1 blank capture returned an invalid ledger$/],
    [[ok(0, "about:blank"), ok(1, pageURL), { exit: 1 }], 2, /^The pair 2 blank capture failed \(1\)$/],
    [[ok(0, "about:blank"), { exit: rejectedExitCode, stdout: '{"outcome":"rejected","reason":"crashed"}' }], 1,
      /^The pair 1 site capture exited 75 without a recognized rejection report$/],
    [[{ exit: rejectedExitCode, stdout: "" }], 1, /without a recognized rejection report/],
    [[reject("insufficient-traffic"), { exit: rejectedExitCode, stdout: '{"outcome":"rejected","reason":"kernel-drops"}\n' }], 2,
      /^The pair 2 blank capture exited 75 without a recognized rejection report$/],
    [[reject("insufficient-traffic"), ok(1, "about:blank"), reject("document-not-found")], 2,
      /^Accepted 0 of 2 pairs, below the minimum of 1\. Rejected: 1 blank insufficient-traffic, 2 site document-not-found$/],
    [[ok(0, "about:blank"), ok(1, pageURL), reject("insufficient-traffic")], 2,
      /^Accepted 1 of 2 pairs, below the minimum of 2\. Rejected: 2 blank insufficient-traffic$/, 2],
  ];
  for (const [plan, pairs, message, minAccepted] of cases) {
    const fixture = series(plan, pairs);
    await assert.rejects(runSeries({ ...fixture.options, minAccepted }, { driver: fixture.driver, log: () => {} }), { message });
    assert.deepEqual(readdirSync(fixture.seriesDir()), ["private"]);
  }
});

test("series cancellation stops the running capture and publishes nothing", async (t) => {
  const root = mkdtempSync(join(scratch, "cancel-"));
  const marker = join(root, "started");
  const fixture = series([ok(0, "about:blank"), { hang: marker }], 1);
  const controller = new AbortController();
  const running = runSeries(fixture.options, { driver: fixture.driver, signal: controller.signal, log: () => {} });
  const settled = running.catch(() => {});
  t.after(async () => {
    controller.abort();
    await settled;
  });
  const deadline = Date.now() + 10000;
  while (!existsSync(marker) && Date.now() < deadline) await delay(20);
  const pid = Number(readFileSync(marker, "utf8"));
  assert.ok(Number.isSafeInteger(pid) && pid > 0, `the hung capture's marker holds no pid: ${pid}`);
  controller.abort();
  await assert.rejects(running, { message: "Byte ledger series interrupted" });
  assert.throws(() => process.kill(pid, 0), { code: "ESRCH" });
  assert.deepEqual(readdirSync(fixture.seriesDir()), ["private"]);
});

test("replays a legacy Mini archive only when asked and keeps its status unknown", () => {
  const root = mkdtempSync(join(scratch, "legacy-"));
  mkdirSync(join(root, "netlog/mini"), { recursive: true });
  const rows = [];
  for (const [index, scenario] of ["blank", "site"].entries()) {
    const { netLog, report } = rawCapture(index, scenario === "blank" ? "about:blank" : pageURL);
    for (const event of netLog.events) {
      if (event.type === types.HTTP_TRANSACTION_READ_RESPONSE_HEADERS) event.params = { headers: publicResponseHeaders(event.params.headers) };
      if (event.type === types.URL_REQUEST_START_JOB) delete event.params.initiator;
    }
    netLog.events[0].params.initiator = `chrome-extension://${UBO_ID}`;
    const path = `netlog/mini/${scenario}-1.netlog.json`;
    writeFileSync(join(root, path), JSON.stringify(netLog));
    const { httpReceived, ...capture } = report;
    rows.push({ host: "Mini", mode: "baseline", scenario, run: 1, netLog: path,
      capture: { ...capture, peers: report.peers.map((peer) => ({ ...peer, address: peer.address && "peer-1" })),
        capture: { kernelDrops: 0, tcpdumpVersion: "tcpdump" }, httpResponseBytes: httpReceived[0].received } });
  }
  const input = join(root, "captures.jsonl");
  writeFileSync(input, rows.map((row) => `${JSON.stringify(row)}\n`).join(""));
  assert.throws(() => buildRecords(input), /Pass --legacy/);
  const records = buildRecords(input, { legacy: true });
  assert.deepEqual(Object.keys(records[1]).slice(0, 6), ["host", "mode", "scenario", "run", "startedAt", "seconds"]);
  assert.deepEqual(records[1].urlhaus, [{ host: "curbengh.github.io", bytes: 3000, header: ["content-length: 3000", "content-encoding: gzip"], lastReadMs: 300 }]);
  assert.equal(records[1].mirror, "gzip");
  assert.throws(() => matchedPairAccounting(records), /Pass --legacy/);
  assert.equal(matchedPairAccounting(records, { legacy: true }).count, 1);
  const differentSite = { ...rows[1], run: 2, capture: { ...rows[1].capture, url: "https://different.example/" } };
  writeFileSync(input, [...rows, differentSite].map((row) => `${JSON.stringify(row)}\n`).join(""));
  assert.throws(() => buildRecords(input, { legacy: true }), /Legacy Mini baseline uses more than one HTTPS target/);
  writeFileSync(input, rows.map((row) => `${JSON.stringify(row)}\n`).join(""));
  assert.throws(() => matchedPairAccounting(records.map((row) => ({ ...row, host: "Primary" }))),
    /Record 1 does not use the current schema/);
  const mixed = records.map((row, index) => index ? { ...row, urlhaus: row.urlhaus.map((response) => ({ ...response, status: 200 })) } : row);
  assert.throws(() => matchedPairAccounting(mixed, { legacy: true }), /Record 2 does not use the legacy schema/);

  const unmatchedStatus = JSON.parse(readFileSync(join(root, rows[0].netLog), "utf8"));
  unmatchedStatus.events.push({ type: types.HTTP_TRANSACTION_READ_RESPONSE_HEADERS, time: "999999999", source: { id: 99, type: 1 },
    params: { headers: [], status: 206 } });
  writeFileSync(join(root, rows[0].netLog), JSON.stringify(unmatchedStatus));
  assert.throws(() => buildRecords(input, { legacy: true }), /cannot carry a response status/);
  unmatchedStatus.events.pop();

  const withStatus = JSON.parse(readFileSync(join(root, rows[0].netLog), "utf8"));
  withStatus.events[1].params.status = 200;
  writeFileSync(join(root, rows[0].netLog), JSON.stringify(withStatus));
  assert.throws(() => buildRecords(input, { legacy: true }), /cannot carry a response status/);
  writeFileSync(input, `${JSON.stringify({ ...rows[1], netLog: "netlog/primary/site-1.netlog.json", host: "Primary" })}\n`);
  assert.throws(() => buildRecords(input, { legacy: true }), /Unexpected relative NetLog path netlog\/primary/);
  assert.equal(mirrorEncoding([{ status: 200, bytes: 3000, header: ["content-length: 3000"] }], { legacy: true }), "unclassified");
  assert.equal(mirrorEncoding([{ bytes: 3000, header: ["content-length: 3000"] }]), "unclassified");
});
