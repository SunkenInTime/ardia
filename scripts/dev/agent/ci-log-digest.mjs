#!/usr/bin/env node
import { existsSync, mkdirSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";
import { fileURLToPath } from "node:url";

const HELP = `Turn the log of an Agent check run into what an agent needs to read: the failures first, then the end of the output

  gh run view <run-id> --log | scripts/dev/agent/ci-log-digest.mjs --save <file> [--failed]

Saves the command's whole output, without colours, in <file> and prints its last 120 lines. With --failed it first
prints the failure lines that come before those, each with its line number in <file>. GitHub labels every step of
some logs "UNKNOWN STEP"; the command's output is then found by the line that starts it. Exits 3 when the log
holds no output of the command.`;

export const TAIL_LINES = 120;
export const NO_OUTPUT = 3;
export const MAX_FAILURES = 40;
const MAX_WIDTH = 300;
const COMMAND_STARTS = /^exec bash -c "\$AGENT_COMMAND"$/;
const AFTER_COMMAND = /^(?:Post job cleanup\.|##\[group\]Run |Cleaning up orphan processes)/;
const FAILURE = /^\s*(?:error(?:\[[\w-]+\])?: |not ok \d|✖ (?!failing tests:)|test .+ \.\.\. FAILED$|FAIL(?:ED)?\b[ :\[]|Diff in |AssertionError|Traceback |##\[error\](?!Process completed))|\bpanicked at |: command not found$/;

export function commandOutput(log) {
  const lines = log.split("\n").filter(Boolean).flatMap((line) => {
    const [job, step, ...rest] = line.split("\t");
    const text = rest.join("\t").replace(/^\uFEFF?[0-9T:.-]+Z ?/, "").replace(/\r$/, "").replace(/(?:\x1b|\^\[)\[[0-9;]*[A-Za-z]/g, "");
    return job === "Command" ? [{ step, text }] : [];
  });
  const named = lines.filter(({ step }) => step === "Run").map(({ text }) => text);
  const all = named.length ? named : lines.map(({ text }) => text);
  const started = all.findIndex((text) => COMMAND_STARTS.test(text));
  if (started < 0) return named;
  const settings = all.indexOf("##[endgroup]", started);
  const output = all.slice((settings < 0 ? started : settings) + 1);
  const ended = named.length ? -1 : output.findIndex((text) => AFTER_COMMAND.test(text));
  return ended < 0 ? output : output.slice(0, ended);
}

export function digest(output, { failed }) {
  const from = Math.max(0, output.length - TAIL_LINES);
  const clip = (text) => (text.length > MAX_WIDTH ? `${text.slice(0, MAX_WIDTH)}…` : text);
  const seen = new Set();
  const failures = failed
    ? output.slice(0, from).flatMap((text, index) => {
        if (!FAILURE.test(text) || seen.has(text)) return [];
        seen.add(text);
        return [`${index + 1}: ${clip(text)}`];
      })
    : [];
  const hidden = failures.length - MAX_FAILURES;
  return [
    ...(failures.length ? [`== failure lines before the last ${TAIL_LINES} ==`, ...failures.slice(0, MAX_FAILURES)] : []),
    ...(hidden > 0 ? [`(${hidden} more)`] : []),
    ...(failures.length ? [`== last ${TAIL_LINES} lines ==`] : []),
    ...output.slice(from),
  ];
}

function main(args) {
  const save = args[args.indexOf("--save") + 1];
  const output = commandOutput(readFileSync(0, "utf8"));
  if (!output.length) return NO_OUTPUT;
  mkdirSync(dirname(save), { recursive: true });
  writeFileSync(save, `${output.join("\n")}\n`);
  console.log(digest(output, { failed: args.includes("--failed") }).join("\n"));
  return 0;
}

const self = fileURLToPath(import.meta.url);

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === realpathSync(self)) {
  const args = process.argv.slice(2);
  const help = args.includes("-h") || args.includes("--help");
  if (help || !args.includes("--save") || !args[args.indexOf("--save") + 1]) {
    (help ? console.log : console.error)(HELP);
    process.exitCode = help ? 0 : 64;
  } else process.exitCode = main(args);
}
