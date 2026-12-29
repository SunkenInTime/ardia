import { spawn } from "node:child_process";
import { once } from "node:events";
import { closeSync, existsSync, mkdirSync, mkdtempSync, openSync, readFileSync, realpathSync, renameSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { parseRejection, rejectedExitCode } from "./capture-outcome.mjs";

const help = `Usage: run-pairs.mjs --out SCRATCH_ROOT --app GPUI.app --interface en1
  --revision APP_COMMIT --url HTTPS_URL [--pairs 6] [--min-accepted 1] [--seconds 30]

Attempt the given number of alternating fresh blank and HTTPS capture pairs.
A pair whose capture exits with a recognized quality rejection is left out and
the series continues. Keep the original data in private/. Write redacted records,
URLhaus-matched accounting and series.json outcomes to share/ only if enough
pairs passed.`;

const tools = fileURLToPath(new URL(".", import.meta.url));
const defaultDriver = join(tools, "../byte-ledger.mjs");
const countFields = ["sent", "received", "packets"];

function hasCounts(value) {
  return countFields.every((key) => Number.isSafeInteger(value?.[key]) && value[key] >= 0);
}

function isCaptureReport(report, options, url) {
  return report?.url === url && report.interface === options.interface && report.seconds === options.seconds &&
    report.build?.reportedSourceRevision === options.revision && Number.isFinite(Date.parse(report.startedAt)) &&
    [report.benchmark?.scriptSha256, report.build.binarySha256, report.build.chromiumSha256]
      .every((hash) => typeof hash === "string" && /^[a-f0-9]{64}$/.test(hash)) &&
    report.host?.model && report.host?.osBuild && report.capture?.kernelDrops === 0 &&
    typeof report.capture.netLog === "string" && existsSync(report.capture.netLog) &&
    [report.total, report.processes?.app, report.processes?.chromiumHelpers, report.viaEffectivePid,
      report.dnsPort53, report.dnsPort53?.viaEffectivePid].every(hasCounts) &&
    Array.isArray(report.peers) && report.peers.every(hasCounts) &&
    Array.isArray(report.timeBuckets) && report.timeBuckets.every(hasCounts) &&
    Array.isArray(report.httpReceived) && report.httpReceived.every(({ received }) => Number.isSafeInteger(received) && received > 0);
}

export function parseSeriesArgs(argv) {
  const { values } = parseArgs({ args: argv, options: {
    out: { type: "string" }, app: { type: "string" }, interface: { type: "string" },
    revision: { type: "string" }, url: { type: "string" }, pairs: { type: "string", default: "6" },
    "min-accepted": { type: "string", default: "1" },
    seconds: { type: "string", default: "30" }, help: { type: "boolean", short: "h" },
  } });
  if (values.help) return null;
  if (!values.out || !values.app || !/^en\d+$/.test(values.interface ?? "") || !/^[\da-f]{40}$/.test(values.revision ?? "")) {
    throw new Error(help);
  }
  const url = URL.parse(values.url ?? "");
  if (!url || url.protocol !== "https:" || url.username || url.password) {
    throw new Error("--url must be an HTTPS URL without credentials");
  }
  const pairs = Number(values.pairs);
  const minAccepted = Number(values["min-accepted"]);
  const seconds = Number(values.seconds);
  if (!/^[1-9][0-9]?$/.test(values.pairs) || !/^[1-9][0-9]?$/.test(values.seconds) || seconds < 5 || seconds > 60) {
    throw new Error("Use 1–99 pair attempts and a 5–60 second capture window.");
  }
  if (!/^[1-9][0-9]?$/.test(values["min-accepted"]) || minAccepted > pairs) {
    throw new Error("--min-accepted must be between 1 and --pairs.");
  }
  return { out: values.out, app: values.app, interface: values.interface, revision: values.revision, url: url.href, pairs, minAccepted, seconds };
}

export async function runSeries(options, { signal, driver = defaultDriver, log = console.log } = {}) {
  mkdirSync(options.out, { recursive: true, mode: 0o700 });
  const series = mkdtempSync(join(resolve(options.out), "byte-ledger-series."));
  const privateDir = join(series, "private");
  const staging = join(series, "share-preparing");
  mkdirSync(privateDir, { mode: 0o700 });
  log(`Series directory ${series}`);

  let child;
  const interrupted = () => new Error("Byte ledger series interrupted");
  const interrupt = () => child?.kill("SIGTERM");
  signal?.addEventListener("abort", interrupt, { once: true });

  async function run(command, args, output) {
    if (signal?.aborted) throw interrupted();
    const stdout = output ? openSync(output, "wx", 0o600) : "inherit";
    try {
      child = spawn(command, args, { stdio: ["ignore", stdout, "inherit"] });
    } finally {
      if (typeof stdout === "number") closeSync(stdout);
    }
    const [code, signalName] = await once(child, "close");
    child = undefined;
    if (signal?.aborted) throw interrupted();
    return { code, signalName };
  }

  async function step(command, args, output) {
    const { code, signalName } = await run(command, args, output);
    if (code !== 0) throw new Error(`${args[0]} failed (${signalName ?? code})`);
  }

  async function capture(args, output, label, url) {
    const { code, signalName } = await run(process.execPath, [driver, ...args], output);
    if (code === 0) {
      try {
        if (isCaptureReport(JSON.parse(readFileSync(output, "utf8")), options, url)) return null;
      } catch (error) {
        throw new Error(`The ${label} capture returned an invalid ledger`, { cause: error });
      }
      throw new Error(`The ${label} capture returned an invalid ledger`);
    }
    if (code === rejectedExitCode) {
      const reason = parseRejection(readFileSync(output, "utf8"));
      if (reason) return reason;
      throw new Error(`The ${label} capture exited ${rejectedExitCode} without a recognized rejection report`);
    }
    throw new Error(`The ${label} capture failed (${signalName ?? code})`);
  }

  try {
    const common = ["--app", resolve(options.app), "--out", privateDir, "--interface", options.interface,
      "--revision", options.revision, "--seconds", String(options.seconds), "--net-log"];
    const reports = [];
    const accepted = [];
    const rejected = [];
    for (let pair = 1; pair <= options.pairs; pair += 1) {
      const attempts = [["blank", common], ["site", [...common, "--url", options.url]]]
        .map(([scenario, args]) => ({ scenario, args, path: join(privateDir, `attempt-${scenario}-${pair}.json`) }));
      let rejection;
      for (const attempt of attempts) {
        const reason = await capture(attempt.args, attempt.path, `pair ${pair} ${attempt.scenario}`,
          attempt.scenario === "blank" ? "about:blank" : options.url);
        if (reason) {
          rejection = { pair, scenario: attempt.scenario, reason };
          break;
        }
      }
      if (rejection) {
        rejected.push(rejection);
        log(`Rejected pair ${pair} of ${options.pairs}: ${rejection.scenario} ${rejection.reason}`);
        continue;
      }
      for (const attempt of attempts) {
        const report = join(privateDir, `${attempt.scenario}-${pair}.json`);
        renameSync(attempt.path, report);
        reports.push(report);
      }
      accepted.push(pair);
      log(`Accepted pair ${pair} of ${options.pairs}`);
    }
    const minimum = options.minAccepted ?? 1;
    if (accepted.length < minimum) {
      const reasons = rejected.map(({ pair, scenario, reason }) => `${pair} ${scenario} ${reason}`).join(", ");
      throw new Error(`Accepted ${accepted.length} of ${options.pairs} pairs, below the minimum of ${minimum}. Rejected: ${reasons}`);
    }

    await step(process.execPath, [join(tools, "extract-public-netlog.mjs"), join(privateDir, "portable-netlog"), ...reports]);
    await step("python3", [join(tools, "prepare-ledger-input.py"), staging, "--primary", privateDir]);
    const records = join(staging, "runs.jsonl");
    const accounting = join(staging, "pair-accounting.json");
    await step(process.execPath, [join(tools, "build-ledger-records.mjs"), join(staging, "captures.jsonl")], records);
    await step(process.execPath, [join(tools, "compare-matched-ledger.mjs"), records], accounting);
    const { count } = JSON.parse(readFileSync(accounting, "utf8"));
    const outcome = { attemptedPairs: options.pairs, minimumAcceptedPairs: minimum, acceptedPairs: accepted.length, rejectedPairs: rejected.length,
      mirrorMatchedPairs: count, accepted, rejected };
    writeFileSync(join(staging, "series.json"), `${JSON.stringify(outcome, null, 2)}\n`, { flag: "wx", mode: 0o600 });
    if (signal?.aborted) throw interrupted();
    const share = join(series, "share");
    renameSync(staging, share);
    log(`Shareable evidence ${share}`);
    return { series, share, ...outcome };
  } finally {
    signal?.removeEventListener("abort", interrupt);
  }
}

async function main() {
  const options = parseSeriesArgs(process.argv.slice(2));
  if (!options) return console.log(help);
  const controller = new AbortController();
  const abort = () => controller.abort();
  process.on("SIGINT", abort);
  process.on("SIGTERM", abort);
  await runSeries(options, { signal: controller.signal });
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    console.error(error.message);
    process.exitCode = 1;
  });
}
