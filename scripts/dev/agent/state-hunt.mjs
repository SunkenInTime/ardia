#!/usr/bin/env node
import { execFile, spawn } from "node:child_process";
import { once } from "node:events";
import { appendFileSync, existsSync, mkdirSync, realpathSync, writeFileSync } from "node:fs";
import { availableParallelism } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { endGroup } from "../../lib/end-group.mjs";
import { groupAlive } from "../../lib/pid.mjs";

const HELP = `Runs a random state test of crates/state for minutes instead of seconds, and groups what fails by kind.

  scripts/dev/agent/state-hunt [--seconds 540] [--cases 1500] [--jobs <cores>] [--show 3] [--test NAME] [--out DIR]
  scripts/dev/agent/state-hunt --replay LIST [--before COMMIT] [--test NAME] [--jobs <cores>] [--show 3]

It uses every core, so run it on CI: its 8 cores try about 2.5 million sequences in 9 minutes.

  scripts/dev/agent/run --ci --runner ubuntu --timeout 1500 --artifact target/state-hunt -- scripts/dev/agent/state-hunt

  --seconds N  start no new run after N seconds; a run in progress finishes
  --cases N    sequences in one run, which ends at its first failure
  --jobs N     runs at the same time
  --show N     inputs to print for each kind, shortest first
  --test NAME  the test (any_sequence_of_actions_keeps_the_state_consistent)
  --out DIR    where failures.txt gets every failure as it is found (target/state-hunt)

A kind is the message without its ids, addresses and numbers. An input is printed as Rust for a test in
crates/state/tests/integration/action_sequences.rs. main fails in known ways too, so compare the kinds
with a hunt on main.

To see what a change fixes, replay the inputs that earlier hunts saved. Two hunts draw different sequences, so a rare
kind can be missing by chance. A replay takes 2 to 3 minutes:

  scripts/dev/agent/run --ci --runner ubuntu -- scripts/dev/agent/state-hunt --replay LIST --before $(git merge-base HEAD origin/main)

  --replay LIST    run every input in LIST once more: a failures.txt, or any text with inputs at the end of its lines, such
                   as what a hunt printed. Steps of the random test are all an input may hold; with any other code in the
                   list nothing runs. Keep it where git doesn't ignore it, or scripts/dev/agent/run leaves it out.
                   With --ci the file goes on a public branch, so never pass one with private notes or diagnostics
  --test NAME      the test the inputs come from, if the hunt had one too
  --before COMMIT  replay at this commit too, and say which inputs are fixed, fail the same way or fail only here

Exits 0 when the hunt ran, whatever it found, and 1 when the test didn't build or didn't run.`;

const RUN_LIMIT_MS = 600_000;
const TEST_FAILED = "exited with code 101";
const CALLED_OFF = "called off";
const REPORT = /Test failed: ([\s\S]*?)\nminimal failing input: \w+ = ([\s\S]*?)\n\s*successes: (\d+)/;

export function kindOf(message) {
  const plain = message.replace(/ at \S+\.rs:\d+\.?\s*$/, "").replace(/"(?:\\.|[^"\\])*"/g, '""');
  let kind = "";
  let depth = 0;
  for (const char of plain) {
    if ("([{".includes(char)) {
      if (depth === 0) kind += `${char}…`;
      depth += 1;
    } else if (")]}".includes(char)) {
      depth = Math.max(0, depth - 1);
      if (depth === 0) kind += char;
    } else if (depth === 0) {
      kind += char;
    }
  }
  return kind.replace(/""/g, '"…"').replace(/\d+/g, "N").replace(/\s+/g, " ").trim().slice(0, 200);
}

function boxed(text, name) {
  const at = text.indexOf(`${name}(`);
  if (at < 0) return text;
  const start = at + name.length + 1;
  let end = start;
  for (let depth = 1; end < text.length; end++) {
    if (text[end] === "(") depth += 1;
    if (text[end] === ")" && --depth === 0) break;
  }
  return `${text.slice(0, start)}Box::new(${text.slice(start, end)})${boxed(text.slice(end), name)}`;
}

export function asRust(input) {
  const line = input
    .replace(/\s+/g, " ")
    .replace(/,\s*([\])}])/g, "$1")
    .replace(/([[(]) /g, "$1")
    .replace(/ ([\])])/g, "$1")
    .replace(/(?<![\w!])\[/g, "vec![")
    .replace(/Crafted \{[^{}]*\}/g, "Box::new($&)");
  return boxed(line, "Rearrange");
}

export function howItEnded(error) {
  if (!error) return "";
  if (error.code === "ERR_CHILD_PROCESS_STDIO_MAXBUFFER") return "stopped because it printed too much";
  if (error.killed && error.signal) return `stopped after ${RUN_LIMIT_MS / 1000} s`;
  return error.signal ? `ended by ${error.signal}` : `exited with code ${error.code}`;
}

export function readRun(output, cases, ended = "") {
  const passed = /^test result: ok\. (\d+) passed/m.exec(output);
  const missing = passed?.[1] === "0";
  if (passed && !ended) return { missing, sequences: cases * Number(passed[1]) };
  const report = REPORT.exec(output);
  if (report) {
    const message = report[1].replace(/\s+/g, " ").trim();
    const then = ["", TEST_FAILED, CALLED_OFF].includes(ended) ? "" : `, then ${ended}`;
    return { missing, sequences: Number(report[3]) + 1, failure: { kind: `${kindOf(message)}${then}`, message: `${message}${then}`, input: asRust(report[2]) } };
  }
  if (ended === CALLED_OFF) return { missing, sequences: 0 };
  const end = output.trim().split("\n").slice(-5).join(" ").slice(-600) || "it printed nothing";
  const started = /^running \d+ tests?$/m.test(output);
  return { missing, started, sequences: 0, failure: { kind: "ended without a report", message: ended ? `${end}; ${ended}` : end, input: "" } };
}

export function startProblem(run) {
  return run.started === false && !run.missing ? new Error(`the test program ended before its test started: ${run.failure.message}`) : null;
}

export function grouped(failures) {
  const kinds = new Map();
  for (const failure of failures) kinds.set(failure.kind, [...(kinds.get(failure.kind) ?? []), failure]);
  return [...kinds]
    .map(([kind, found]) => ({ kind, found: found.toSorted((a, b) => a.input.length - b.input.length) }))
    .sort((a, b) => b.found.length - a.found.length || a.kind.localeCompare(b.kind));
}

export async function build(root, targetDir, halt) {
  const args = ["test", "--locked", "-p", "state", "--test", "integration", "--no-run", "--message-format=json"];
  const env = { ...process.env, CARGO_PROFILE_TEST_OPT_LEVEL: "2", CARGO_PROFILE_DEV_OPT_LEVEL: "2", ...(targetDir && { CARGO_TARGET_DIR: targetDir }) };
  const detached = !!halt && process.platform !== "win32";
  const child = spawn("cargo", args, { cwd: root, env, detached, stdio: ["ignore", "pipe", "inherit"] });
  const cancel = Promise.withResolvers();
  if (halt) halt.callOff = () => cancel.reject(halt.error);
  let owned = detached;
  child.once("exit", () => {
    if (owned && !child.stdout.readableEnded) owned = groupAlive(child.pid);
  });
  let bytes = 0;
  let executable = "";
  let parseError;
  child.stdout.on("data", (chunk) => {
    bytes += chunk.length;
    if (bytes > (1 << 28)) cancel.reject(new Error("the build printed more than 256 MiB"));
  });
  const lines = createInterface({ input: child.stdout });
  lines.on("line", (line) => {
    if (!line.startsWith("{")) return;
    try {
      const item = JSON.parse(line);
      if (item.executable && item.target?.name === "integration") executable = item.executable;
    } catch (error) {
      parseError ??= error;
    }
  });
  lines.on("error", cancel.reject);
  const closed = once(child, "close");
  try {
    const [status] = await Promise.race([closed, cancel.promise]);
    if (status !== 0) return "";
  } catch (error) {
    if (!child.pid) throw error;
    child.stdout.destroy();
    try {
      if (owned) await endGroup(child);
      else child.kill("SIGKILL");
      await closed;
    } catch (failure) {
      if (!halt) throw failure;
      halt.keepTree = true;
      throw Object.assign(new Error(`${error.message}; ${failure.message}; kept ${root}`), { exitCode: error.exitCode });
    }
    throw error;
  }
  if (parseError) throw parseError;
  return executable;
}

export function testRuns(exe, { cwd, cases }) {
  const env = { ...process.env, ARDIA_STATE_CASES: String(cases), PROPTEST_DISABLE_FAILURE_PERSISTENCE: "1" };
  const options = { cwd, env, encoding: "utf8", maxBuffer: 1 << 28, timeout: RUN_LIMIT_MS, killSignal: "SIGKILL" };
  const running = new Set();
  const calledOff = new Set();
  const start = (...test) =>
    new Promise((done, fail) => {
      const child = execFile(exe, test, options, (error, stdout, stderr) => {
        running.delete(child);
        if (error?.syscall?.startsWith("spawn")) return fail(new Error(`the test didn't start: ${error.message}`));
        const ended = calledOff.has(child) && error?.signal ? CALLED_OFF : howItEnded(error);
        done(readRun(`${stdout}\n${stderr}`, cases, ended));
      });
      running.add(child);
    });
  const callOff = () => {
    for (const child of running) if (child.kill("SIGKILL")) calledOff.add(child);
  };
  return { start, callOff };
}

export const counted = (n, noun) => `${n.toLocaleString("en-US")} ${noun}${n === 1 ? "" : "s"}`;

async function main() {
  const text = (value) => ({ type: "string", default: value });
  const { values } = parseArgs({
    options: {
      help: { type: "boolean", short: "h" },
      seconds: text("540"),
      cases: text("1500"),
      jobs: text(String(availableParallelism())),
      show: text("3"),
      test: text("any_sequence_of_actions_keeps_the_state_consistent"),
      out: text("target/state-hunt"),
      replay: { type: "string" },
      before: { type: "string" },
    },
  });
  if (values.help) return console.log(HELP);
  const [seconds, cases, jobs, show] = ["seconds", "cases", "jobs", "show"].map((name) => {
    const least = name === "cases" || name === "jobs" ? 1 : 0;
    if (!/^\d+$/.test(values[name]) || Number(values[name]) < least) throw new Error(`--${name} takes a whole number from ${least}`);
    return Number(values[name]);
  });
  if (values.before && !values.replay) throw new Error("--before goes with --replay");
  const root = fileURLToPath(new URL("../../..", import.meta.url));
  const out = resolve(values.out);
  if (values.replay) {
    mkdirSync(out, { recursive: true });
    const { replay } = await import("./state-replay.mjs");
    return replay(root, { list: values.replay, before: values.before, jobs, show, out, test: values.test });
  }
  const exe = await build(root);
  if (!exe) throw new Error("the test didn't build");
  const list = join(out, "failures.txt");
  mkdirSync(out, { recursive: true });
  writeFileSync(list, "");

  const began = performance.now();
  const elapsed = () => Math.round((performance.now() - began) / 1000);
  const failures = [];
  const seen = new Set();
  let runs = 0;
  let sequences = 0;
  let broken = null;
  const tests = testRuns(exe, { cwd: join(root, "crates/state"), cases });
  const giveUp = (error) => {
    broken ??= error;
    tests.callOff();
  };
  const worker = async () => {
    do {
      const run = await tests.start(values.test).catch(giveUp);
      if (!run) return;
      const problem = startProblem(run);
      if (problem) return giveUp(problem);
      if (run.missing) giveUp(new Error(`no test is called ${values.test}`));
      runs += 1;
      sequences += run.sequences;
      if (!run.failure) continue;
      const { kind, message, input } = run.failure;
      failures.push(run.failure);
      appendFileSync(list, `${kind}\n  ${message}\n  ${input}\n\n`);
      if (!seen.has(kind)) console.log(`state-hunt: new after ${elapsed()} s: ${kind}`);
      seen.add(kind);
    } while (!broken && elapsed() < seconds);
  };
  await Promise.all(Array.from({ length: jobs }, worker));
  const saved = failures.length ? `\nstate-hunt: every failure is in ${list}` : "";
  if (broken) {
    if (saved) console.log(saved);
    throw broken;
  }

  const kinds = grouped(failures);
  console.log(`\nstate-hunt: ${counted(sequences, "sequence")} in ${counted(runs, "run")} and ${elapsed()} s, ${counted(failures.length, "failure")} of ${counted(kinds.length, "kind")}`);
  for (const { kind, found } of kinds) {
    console.log(`\n${String(found.length).padStart(5)}x ${kind}`);
    for (const { message, input } of found.slice(0, show)) console.log(`       ${message.slice(0, 600)}\n       ${input}`);
  }
  if (saved) console.log(saved);
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) {
  main().catch((error) => {
    console.error(`state-hunt: ${error.message}`);
    process.exitCode = error.exitCode ?? 1;
  });
}
