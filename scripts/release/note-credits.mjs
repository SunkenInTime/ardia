#!/usr/bin/env node
import { execFile } from "node:child_process";
import { existsSync, readFileSync, realpathSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { REPO } from "../lib/repo.mjs";

const USAGE = `usage: scripts/release/note-credits.mjs <notes file>...    reads GitHub, changes nothing
For each "Thanks, [@handle](<PR>)" it checks who wrote that PR: whose PR it continues and whose commits it holds.
Exits 0 when they are thanked, 1 when someone is missing, 64 for a wrong command.`;
const AT_ONCE = 8;
const TOOLS = /\[bot\]$|^(?:claude|codex|copilot|cursoragent|web-flow)$/i;
const CREDIT = new RegExp(`\\[@([\\w-]+)\\]\\(https://github\\.com/${REPO}/pull/(\\d+)\\)`, "g");
const TAKEN_OVER = /\b(?:continu(?:es|ation|ing)|carr(?:y|ies|ied)|tak(?:es?|en|ing) over|takeover)\b[^\n]{0,90}?(?:#|\/pull\/)(\d+)\b/gi;
const NAMED = /(?:#|\/pull\/)(\d+)\b/g;
const NOREPLY = /^co-authored-by:.*<(?:\d+\+)?([\w-]+)@users\.noreply\.github\.com>/gim;

export const PULL_FIELDS = "{login: .user.login, title, body}";
export const COMMIT_FIELDS = ".[] | {login: .author.login, message: .commit.message, merge: (.parents | length > 1)}";
export const handles = (list) => list.split("\n").map((line) => line.trim().toLowerCase()).filter(Boolean);

const same = (a, b) => a.toLowerCase() === b.toLowerCase();
const creditsIn = (text) => [...text.matchAll(CREDIT)].map(([, login, number]) => ({ login, number }));

async function writersOf(number, { pull, commits, team, owner }) {
  const merged = await pull(number);
  if (!merged) return [];
  const text = `${merged.title}\n${merged.body ?? ""}`;
  const links = [number, ...[...text.matchAll(NAMED)].map((match) => match[1])];
  const writers = new Map();
  const add = (login, why) => {
    if (!login || TOOLS.test(login) || writers.has(login.toLowerCase())) return;
    writers.set(login.toLowerCase(), { login, why, links });
  };
  if (!team.includes(merged.login.toLowerCase())) add(merged.login, "someone else opened it");
  const continued = [...text.matchAll(TAKEN_OVER)].map((match) => match[1]);
  for (const from of new Set(continued.filter((candidate) => candidate !== number))) {
    const original = await pull(from);
    if (original && !same(original.login, merged.login) && !owner.includes(original.login.toLowerCase())) add(original.login, `it continues #${from}`);
  }
  for (const { login, message, merge } of await commits(number)) {
    if (merge) continue;
    for (const name of [login, ...[...message.matchAll(NOREPLY)].map((match) => match[1])]) {
      if (name && !team.includes(name.toLowerCase())) add(name, "it holds their commits");
    }
  }
  return [...writers.values()];
}

export async function missingCredits(notes, github, checked = []) {
  const everywhere = creditsIn(notes);
  const thanks = notes.split("\n").flatMap((item) => {
    const here = creditsIn(item);
    return here.filter(({ number }) => !checked.includes(number)).map((credit) => ({ ...credit, here }));
  });
  const problems = [];
  for (let start = 0; start < thanks.length; start += AT_ONCE) {
    const answers = await Promise.all(thanks.slice(start, start + AT_ONCE).map(async ({ login, number, here }) =>
      (await writersOf(number, github))
        .filter((writer) => !here.some((credit) => same(credit.login, writer.login)))
        .filter((writer) => !everywhere.some((credit) => same(credit.login, writer.login) && writer.links.includes(credit.number)))
        .map((writer) => `#${number} thanks @${login}, but ${writer.why}: thank @${writer.login}`)));
    problems.push(...answers.flat());
  }
  return [...new Set(problems)];
}

function gh(path, jq) {
  return new Promise((resolve, reject) => {
    execFile("gh", ["api", "--paginate", path, "--jq", jq], { maxBuffer: 64 * 1024 * 1024 }, (error, stdout, stderr) => {
      if (!error) return resolve(stdout.split("\n").filter(Boolean).map((line) => JSON.parse(line)));
      if (stderr.includes("HTTP 404")) return resolve([]);
      reject(new Error(stderr.trim() || error.message));
    });
  });
}

async function patiently(path, jq) {
  for (let turn = 1; ; turn++) {
    try {
      return await gh(path, jq);
    } catch (error) {
      if (turn === 3) throw new Error(`no answer after 3 tries, so this stops rather than guess: ${error.message}`);
      await sleep(turn * (/rate limit/i.test(error.message) ? 20_000 : 2000));
    }
  }
}

async function main(files) {
  if (!files.length || files.some((file) => file.startsWith("-"))) {
    console.error(USAGE);
    return 64;
  }
  const list = (name) => handles(readFileSync(new URL(`../../.github/${name}.td`, import.meta.url), "utf8"));
  const github = {
    pull: async (number) => (await patiently(`repos/${REPO}/pulls/${number}`, PULL_FIELDS))[0],
    commits: (number) => patiently(`repos/${REPO}/pulls/${number}/commits?per_page=100`, COMMIT_FIELDS),
    team: list("TEAM"),
    owner: list("OWNER"),
  };
  let missing = 0;
  for (const file of files) {
    const notes = readFileSync(file, "utf8");
    const problems = await missingCredits(notes, github);
    missing += problems.length;
    console.log(problems.length ? `${file}:\n${problems.map((problem) => `  ${problem}`).join("\n")}` : `${file}: ${creditsIn(notes).length} thanks, nobody missing`);
  }
  return missing ? 1 : 0;
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) {
  process.exitCode = await main(process.argv.slice(2)).catch((error) => {
    console.error(error.message);
    return 1;
  });
}
