import { spawn, spawnSync } from "node:child_process";
import { appendFileSync, closeSync, copyFileSync, existsSync, mkdtempSync, openSync, readFileSync, readSync, readdirSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { availableParallelism, tmpdir } from "node:os";
import { basename, join } from "node:path";
import { StringDecoder } from "node:string_decoder";
import { fileURLToPath } from "node:url";
import { stripVTControlCharacters } from "node:util";
import { Worker } from "node:worker_threads";

const WINDOWS = process.platform === "win32";
const SYSTEMS = { darwin: "macOS", linux: "Linux", win32: "Windows" };
const LONGEST_REASON = 160;
const REASONS_SHOWN = 5;
const LINES_SHOWN = 60;
const READ_AT_ONCE = 1 << 20;
const LUCK_ALLOWED = 0.05;
const ROUNDING = 1e-12;
const CANT_START = [126, 127];
const WHOLE_COMMAND = "the command itself";
const NEVER_LOADED = /^(SyntaxError|IndentationError)\b/;
const MODULE_MISSING = /^(ImportError|ModuleNotFoundError)\b|ERR_MODULE_NOT_FOUND|Cannot find module/;

export function cargoTest(command) {
  let at = command[0] === "env" ? 1 : 0;
  while (command[at] === "--" || /^[A-Za-z_]\w*=/.test(command[at] ?? "")) at++;
  if (!/(^|[\\/])cargo(\.exe)?$/i.test(command[at] ?? "")) return null;
  const cargo = command.slice(0, at + 1);
  if (command[at + 1]?.startsWith("+")) cargo.push(command[++at]);
  if (!["test", "t"].includes(command[at + 1])) return null;
  const end = command.indexOf("--", at);
  const options = command.slice(at + 2, end < 0 ? undefined : end);
  const named = options.some((word) => /^--(lib|bins|tests|examples|benches|all-targets|(bin|test|example|bench)(=.*)?)$/.test(word));
  const target = options.flatMap((word, i) => (word === "--target" ? [options[i + 1]] : word.startsWith("--target=") ? [word.slice(9)] : []))[0];
  return { cargo, named, target, rest: command.slice(at + 1) };
}

const isFile = (name) => /\.[cm]?[jt]s$/.test(name);

export function reader(command = []) {
  const ran = new Map();
  const [suites, tail] = [[], []];
  let summarised = false;
  let framework = command.includes("--test") && command.some((word) => /(^|[\\/])node(\.exe)?$/i.test(word));
  let [none, panicked, panic, error, last] = [false, false, "", "", ""];
  const line = (raw) => {
    const text = stripVTControlCharacters(raw).replace(/\r$/, "");
    tail.push(text.slice(0, 1000));
    if (tail.length > LINES_SHOWN) tail.shift();
    const [, rust, ignored] = text.match(/^test (.+?)(?: - should panic)? \.\.\. ?(ignored)?/) ?? [];
    summarised ||= text === "✖ failing tests:";
    const [, before, suite] = text.match(/^((?: {2})*)▶ (.+?)(?: \([\d.]+ms\))?$/) ?? [];
    if (suite) suites.splice(before.length / 2, Infinity, suite);
    const [, indent, mark, leaf, note] = (!summarised && text.match(/^(\s*)([✔✖﹣]) (.+?) \([\d.]+ms\)(.*)$/)) || [];
    const node = leaf && [...suites.slice(0, indent.length / 2), leaf].join(" > ");
    const [, skipped] = text.match(/ \.\.\. ?(skipped)?/) ?? [];
    const unittest = text.includes(" ... ") && (text.match(/^\w+ \([\w.]+\)/)?.[0] ?? last.match(/^\w+ \([\w.]+\)$/)?.[0]);
    const [, pytest, outcome] = text.match(/^(.+?::.+?) (PASSED|FAILED|ERROR|XPASS|XFAIL|SKIPPED)(?: \(.*\))?(?: +\[ *\d+%\])?$/) ?? [];
    const name = rust ?? node ?? (unittest || pytest);
    if (name && (ignored || mark === "﹣" || note?.includes("# SKIP") || (unittest && skipped) || outcome === "SKIPPED")) none = true;
    else if (name) ran.set(name, (ran.get(name) ?? 0) + 1);
    framework ||= /^running \d+ tests?$|^Ran \d+ tests? in |^TAP version \d+$|^ℹ tests \d+$|^=+ .*\b(passed|failed|errors?|no tests ran)\b.* in [\d.]+s/.test(text);
    none ||= /^running 0 tests$|^(ℹ|#) tests 0$|^Ran 0 tests in |^=+ (no tests ran|\d+ deselected) in /.test(text);
    if (panicked) panic ||= text.trim();
    panicked = /panicked at .*:$/.test(text);
    error ||= text.match(/^\s*(?:error: ['"]?)?((?:\w+\.)*\w*(?:Error|Exception)\b.*)/)?.[1].trim() ?? "";
    if (text.trim()) last = text.trim();
  };
  const result = (failed) => {
    const names = [...ran].flatMap(([name, times]) => Array.from({ length: times }, (_, i) => (i ? `${name} (${i + 1})` : name))).sort();
    const unmatched = !failed && command.some((word) => word.startsWith("--test-name-pattern")) && names.every(isFile);
    return { why: panic || error || last, tail, none: (none && !names.length) || (names.length > 0 && unmatched), tests: names.length ? names : framework ? null : [WHOLE_COMMAND] };
  };
  return { line, result };
}

function readLines(file, each) {
  const [from, buffer, decoder] = [openSync(file, "r"), Buffer.alloc(READ_AT_ONCE), new StringDecoder("utf8")];
  let rest = "";
  for (let size; (size = readSync(from, buffer, 0, buffer.length, null)) > 0; ) {
    const lines = (rest + decoder.write(buffer.subarray(0, size))).split("\n");
    rest = lines.pop();
    if (rest.length > READ_AT_ONCE) lines.push(rest.slice(0, READ_AT_ONCE), (rest = ""));
    lines.forEach(each);
  }
  if (rest) each(rest);
  closeSync(from);
}

export function notTheSame(before, after) {
  const programs = [before, after].map((runs) => [...new Set(runs.map(({ program }) => basename(program).replace(/-[0-9a-f]{16}(\.exe)?$/, "")))]);
  if (programs.some((names) => names.length > 1) || programs[0][0] !== programs[1][0]) return `more than one test program ran (${[...new Set(programs.flat())].join(", ")}), and their results can't be added up. Name one, such as -p CRATE --lib`;
  const [old, now] = [before, after].map((runs) => {
    const first = runs.find(({ tests }) => tests)?.tests;
    return runs.map((run) => ({ ...run, tests: run.same ? first : run.tests }));
  });
  if ([...old, ...now].some(({ ended, tests }) => ended && !tests)) return "its output doesn't name the tests that ran, so the two sides can't be compared. Python's unittest and pytest need -v, Node its spec reporter, and Rust no -q";
  const wanted = now.find(({ tests }) => tests)?.tests ?? [];
  const missing = (from, there) => {
    const known = new Set(there);
    return from.filter((name) => !known.has(name)).slice(0, 3).join(", ");
  };
  const kinds = (runs) => [...new Set(runs.map(({ tests }) => tests))].filter(Boolean);
  for (const tests of kinds(now)) if (missing(wanted, tests) || missing(tests, wanted)) return `with the change, not every run had the same tests: ${missing(wanted, tests) || missing(tests, wanted)}`;
  const seen = kinds(old).flat();
  if (!seen.length) return "without the change it never ran to its end, so nobody can tell which tests ran";
  if (missing(wanted, seen)) return `without the change this didn't run: ${missing(wanted, seen)}. A failure to load, or a test that isn't there, is no failing test`;
  if (missing(seen, wanted)) return `with the change this didn't run: ${missing(seen, wanted)}`;
  for (const tests of kinds(old.filter(({ why }) => !why))) if (missing(wanted, tests)) return `without the change, not every run had the same tests: ${missing(wanted, tests)}`;
  const unnamed = wanted.every((name) => name === WHOLE_COMMAND || isFile(name));
  const loading = old.find(({ why }) => MODULE_MISSING.test(why) || (unnamed && NEVER_LOADED.test(why)));
  return loading ? `without the change the code doesn't load: ${loading.why}` : "";
}

export function chanceByLuck(before, after) {
  if (after.failed || !before.failed) return 1;
  return Array.from({ length: before.failed }, (_, i) => (before.runs - i) / (before.runs + after.runs - i)).reduce((all, one) => all * one, 1);
}

const seconds = (ms) => `${(ms / 1000).toFixed(ms < 10_000 ? 2 : 0)} s`;

export function summary(title, results, wanted) {
  const failed = results.filter(({ why }) => why);
  const times = results.map(({ ms }) => ms).sort((a, b) => a - b);
  const reasons = new Map();
  for (const { why } of failed) {
    const alike = why.replace(/0x[0-9a-f]+|\d+(\.\d+)?/gi, "#");
    reasons.set(alike, { why: reasons.get(alike)?.why ?? why, count: (reasons.get(alike)?.count ?? 0) + 1 });
  }
  const sorted = [...reasons.values()].sort((a, b) => b.count - a.count);
  const lines = [title, `${failed.length} of ${results.length} runs failed`];
  for (const { why, count } of sorted.slice(0, REASONS_SHOWN)) lines.push(`  ${count}x ${why.length > LONGEST_REASON ? `${why.slice(0, LONGEST_REASON)}…` : why}`);
  if (sorted.length > REASONS_SHOWN) lines.push(`  and ${sorted.length - REASONS_SHOWN} other messages`);
  lines.push(`a run took ${seconds(times[Math.floor(times.length / 2)])} (middle), ${seconds(times.at(-1))} (slowest)`);
  if (results.length < wanted) lines.push(`time ran out after ${results.length} of ${wanted} runs`);
  return { lines, failed: failed.length, runs: results.length };
}

export function verdict(before, after) {
  if (after.failed) return { proven: false, text: `it still fails with the change: ${after.failed} of ${after.runs}` };
  if (!before.failed) return { proven: false, text: `it never failed without the change in ${before.runs} runs. Try more runs, or more load with --at-once and --busy` };
  const chance = chanceByLuck(before, after);
  const odds = `If the change did nothing, luck alone would split the failures like this ${chance < 0.001 ? "less than 0.1" : (chance * 100).toFixed(1)}% of the time`;
  if (chance > LUCK_ALLOWED - ROUNDING) return { proven: false, text: `too few failures without the change to tell. ${odds}. Try more runs or more load` };
  return { proven: true, text: `${before.failed} of ${before.runs} runs failed without the change, 0 of ${after.runs} with it. ${odds}` };
}

export const shellQuoted = (words) => words.map((word) => `'${word.replaceAll("'", `'\\''`)}'`).join(" ");

const quietly = (action) => { try { action(); } catch { return; } };
const remove = (path) => quietly(() => rmSync(path, { recursive: true, force: true, maxRetries: 5 }));
const stopTree = (pid) => (WINDOWS ? spawnSync("taskkill", ["/pid", String(pid), "/t", "/f"], { stdio: "ignore" }) : quietly(() => process.kill(-pid, "SIGKILL")));

const active = new Set();

function once(command, file, limit, words) {
  return new Promise((done) => {
    const out = openSync(file, "w");
    const began = performance.now();
    const child = spawn(command[0], command.slice(1), { stdio: ["ignore", out, out], detached: !WINDOWS, windowsHide: true });
    closeSync(out);
    active.add(child.pid);
    let late = false;
    const timer = setTimeout(() => {
      late = true;
      stopTree(child.pid);
    }, limit * 1000);
    const finish = (status, ended) => {
      clearTimeout(timer);
      const ms = performance.now() - began;
      if (!WINDOWS && child.pid) stopTree(child.pid);
      active.delete(child.pid);
      const read = reader(words);
      readLines(file, read.line);
      const { why, ...said } = read.result(late || status !== 0);
      done({ ...said, ms, status, ended: !late && status !== null && status < 126, why: late ? `ran out of time (${limit} s)` : status === 0 ? "" : why || ended });
    };
    child.on("error", (error) => finish(127, error.message));
    child.on("exit", (code, signal) => finish(code, signal ? `stopped by ${signal}` : `exit ${code}`));
  });
}

async function repeat(plan, command) {
  const folder = mkdtempSync(join(tmpdir(), "agent-repeat-runs-"));
  const note = (result) => appendFileSync(plan.results, `${JSON.stringify(result)}\n`);
  try {
    let [next, limit, shown, listed, stopped] = [0, plan.limit, false, "", false];
    const run = async () => {
      const at = ++next;
      const file = join(folder, String(at));
      const { ms, status, why, ended, none, tests, tail } = await once(command, file, limit, plan.command);
      rmSync(file, { force: true });
      if (none && at === 1) return note({ empty: true });
      const bad = none ? "ran no test. Check the test's name and the target" : CANT_START.includes(status) ? `couldn't start: ${why}` : "";
      stopped ||= Boolean(bad);
      if (bad) return note({ bad: `run ${at} ${bad}` });
      const names = ended && tests ? JSON.stringify(tests) : "";
      const same = Boolean(names) && names === listed;
      if (!listed) listed = names;
      note({ ms, why, ended, same, tests: names && !same ? tests : undefined, program: command[0] });
      if (why && !shown) console.log(`repeat: the first run that failed ended with:\n${tail.join("\n")}\n`);
      shown ||= Boolean(why);
      return ms;
    };
    const first = await run();
    if (first === undefined) return;
    limit = Math.max(limit, Math.ceil((first * 10) / 1000));
    const loops = Array.from({ length: plan.busy }, () => new Worker("for (;;);", { eval: true }));
    const until = Date.now() + plan.budget * 1000;
    const lane = async () => {
      while (!stopped && next < plan.runs && Date.now() < until) await run();
    };
    await Promise.all(Array.from({ length: Math.min(plan.atOnce, plan.runs) }, lane));
    await Promise.all(loops.map((loop) => loop.terminate()));
  } finally {
    remove(folder);
  }
}

const hostOf = (cargo) => spawnSync(cargo[0], [...cargo.slice(1), "-vV"], { encoding: "utf8" }).stdout?.match(/^host: (\S+)/m)?.[1];

async function side(kept, name, plan, command, cargo) {
  const [file, results] = [join(kept, `${name}.json`), join(kept, `${name}.jsonl`)];
  const full = { ...plan, command, results };
  writeFileSync(file, JSON.stringify(full));
  writeFileSync(results, "");
  if (cargo) {
    const runner = JSON.stringify(["node", join(kept, "check.mjs"), "--each", file]);
    const [program, ...words] = [...cargo.cargo, "--config", `target.'${cargo.target}'.runner=${runner}`, ...cargo.rest];
    const { status } = spawnSync(program, words, { stdio: "inherit" });
    if (status !== 0) return { problem: `cargo test didn't build or start it (exit ${status})` };
  } else {
    const script = join(kept, "command.sh");
    writeFileSync(script, `exec ${shellQuoted(command)}\n`);
    await repeat(full, ["bash", script]);
  }
  const said = readFileSync(results, "utf8").split("\n").filter(Boolean).map((line) => JSON.parse(line));
  if (!said.length) return { problem: "cargo test started no test program" };
  const bad = said.find((result) => result.bad);
  if (bad) return { problem: bad.bad };
  const counted = said.filter((result) => !result.empty);
  return counted.length ? { counted } : { problem: "the command ran no test. Check the test's name and the target" };
}

async function main([folder, runs, atOnce, busy, ...command]) {
  const kept = mkdtempSync(join(tmpdir(), "agent-repeat-"));
  for (const file of readdirSync(folder)) copyFileSync(join(folder, file), join(kept, file));
  const git = (...args) => spawnSync("git", args, { stdio: "inherit" }).status === 0;
  const stop = (problem, status = 1) => {
    console.log(`repeat: NOT PROVEN: ${problem}`);
    return status;
  };
  try {
    if (!git("rm", "-rqf", "--", folder)) return stop("its own files couldn't be taken out of the checkout", 70);
    const cargo = cargoTest(command);
    if (cargo && !cargo.named) return stop("this cargo test also runs doctests, which can't be repeated. Name what to test, such as --lib or --test NAME");
    if (cargo) cargo.target ??= hostOf(cargo.cargo);
    if (cargo && !cargo.target) return stop("cargo didn't say which system it builds for", 70);
    const lanes = Number(atOnce) || availableParallelism();
    const plan = { runs: Number(runs), atOnce: lanes, busy: Number(busy), limit: Number(process.env.AGENT_TEST_SECONDS) || 120, budget: Number(process.env.AGENT_REPEAT_SECONDS) || 1200 };
    const machine = `${SYSTEMS[process.platform] ?? process.platform} ${process.arch}, ${availableParallelism()} CPUs, ${lanes} at once${plan.busy ? ` beside ${plan.busy} busy loops` : ""}`;
    const patch = join(kept, "patch");
    const both = existsSync(patch);
    const sides = {};
    for (const [name, title] of both ? [["after", "With the change"], ["before", "Without the change"]] : [["now", "This code"]]) {
      if (name === "before") {
        if (!git("apply", "--whitespace=nowarn", patch)) return stop("the change couldn't be reverted; did the command change these files?", 70);
        console.log("repeat: reverted (lines added, lines removed, file):");
        git("apply", "--numstat", patch);
      }
      console.log(`repeat: ${title.toLowerCase()}: ${runs} runs, ${machine}`);
      const made = await side(kept, name, plan, command, cargo);
      if (made.problem) return stop(`${title.toLowerCase()}, ${made.problem}`);
      const programs = new Set(made.counted.map(({ program }) => program)).size;
      sides[name] = { ...summary(title, made.counted, plan.runs * programs), counted: made.counted };
    }
    const unlike = both && !sides.after.failed && notTheSame(sides.before.counted, sides.after.counted);
    const { proven, text } = !both ? { proven: !sides.now.failed } : unlike ? { proven: false, text: unlike } : verdict(sides.before, sides.after);
    const token = folder.split(".").at(-1);
    console.log(`repeat: results ${token}`);
    for (const name of ["before", "after", "now"].filter((one) => sides[one])) {
      const [title, ...rest] = sides[name].lines;
      for (const line of [title, machine, "", ...rest, ...(name === "after" ? ["", `${proven ? "PROVEN" : "NOT PROVEN"}: ${text}`] : [])]) console.log(`repeat ${name}: ${line}`);
      console.log("");
    }
    console.log(`repeat: end of results ${token}`);
    return proven ? 0 : 1;
  } finally {
    remove(kept);
  }
}

function cards(log, prefix, token) {
  const [text, ...finished] = readFileSync(log, "utf8").split(`repeat: results ${token}\n`)[1]?.split(`repeat: end of results ${token}\n`) ?? [];
  if (!finished.length) return console.log("run: the log holds no complete result, so there is no text for a card");
  for (const name of ["before", "after", "now"]) {
    const lines = [...text.matchAll(new RegExp(`^repeat ${name}: ?(.*)$`, "gm"))].map(([, line]) => `${line.trimEnd()}\n`);
    if (!lines.length) continue;
    writeFileSync(`${prefix}.${name}.txt`, lines.join(""));
    console.log(`run: result as text in ${prefix}.${name}.txt`);
  }
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) {
  const [mode, file, ...rest] = process.argv.slice(2);
  for (const signal of ["SIGHUP", "SIGINT", "SIGTERM"]) process.on(signal, () => {
    active.forEach(stopTree);
    process.exit(143);
  });
  if (mode === "--each") await repeat(JSON.parse(readFileSync(file, "utf8")), rest);
  else if (mode === "--cards") cards(file, ...rest);
  else process.exitCode = await main(process.argv.slice(2));
}
