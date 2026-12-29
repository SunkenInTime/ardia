#!/usr/bin/env node
import { existsSync, readdirSync, readFileSync, realpathSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import quota from "../.github/quota/quota.cjs";

const REPO_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const TRACKED = /^tracked:#([1-9][0-9]*)$/;
const ISSUES_PER_QUERY = 100;

export function trackedIssueRefs(repoRoot = REPO_ROOT) {
  const refs = new Map();
  const note = (number, place) => refs.set(number, [...(refs.get(number) ?? []), place]);
  const read = (path) => JSON.parse(readFileSync(resolve(repoRoot, path), "utf8"));
  const noteStatuses = (path, id, statuses) => {
    for (const [key, status] of Object.entries(statuses)) {
      const match = typeof status === "string" && status.match(TRACKED);
      if (match) note(Number(match[1]), `${path} ${id}.${key}`);
    }
  };

  const matrix = read("spec/feature-matrix.json");
  for (const section of ["features", "settings", "commands"]) {
    for (const [id, entry] of Object.entries(matrix[section])) {
      noteStatuses("spec/feature-matrix.json", id, entry);
    }
  }
  for (const file of readdirSync(resolve(repoRoot, "spec/desktop-stubs")).sort()) {
    const path = join("spec/desktop-stubs", file);
    noteStatuses(path, "stubs", read(path).stubs);
  }
  const ops = read("engine/desktop-unsupported-ops.json");
  for (const os of ["linux", "windows"]) {
    for (const [op, entry] of Object.entries(ops[os])) {
      if (entry.status === "tracked") note(entry.issue, `engine/desktop-unsupported-ops.json ${os}.${op}`);
    }
  }
  return refs;
}

export function closedIssueErrors(refs, states) {
  const errors = [];
  for (const [number, places] of [...refs].sort(([a], [b]) => a - b)) {
    const state = states.get(number);
    if (state === "OPEN") continue;
    const more = places.length > 3 ? ` and ${places.length - 3} more` : "";
    const problem = state === undefined ? "wasn't found" : "is closed, or this pull request closes it";
    errors.push(`#${number} ${problem}, but it still tracks ${places.slice(0, 3).join(", ")}${more}; set the real status or point at an open issue`);
  }
  return errors;
}

async function askOnce(fields, { repository, token, request = fetch }) {
  const [owner, name] = repository.split("/");
  const response = await request("https://api.github.com/graphql", {
    method: "POST",
    headers: { authorization: `Bearer ${token}`, "content-type": "application/json" },
    body: JSON.stringify({
      query: `query($owner: String!, $name: String!) { repository(owner: $owner, name: $name) { ${fields} } }`,
      variables: { owner, name },
    }),
  });
  const answer = await response.json();
  if (!answer.data?.repository) {
    const problem = new Error(`GitHub didn't answer for the tracked issues (HTTP ${response.status}): ${JSON.stringify(answer.errors ?? answer.message)}`);
    throw Object.assign(problem, { status: response.status, headers: response.headers, errors: answer.errors });
  }
  return answer.data.repository;
}

function ask(fields, { waiting = quota.waitForTheLimit(), ...options }) {
  return waiting(() => askOnce(fields, options));
}

export async function issuesClosedBy(pullRequest, options) {
  const answer = await ask(`pullRequest(number: ${pullRequest}) { closingIssuesReferences(first: 100) { nodes { number repository { nameWithOwner } } } }`, options);
  if (!answer.pullRequest) throw new Error(`GitHub didn't find pull request #${pullRequest}`);
  const here = options.repository.toLowerCase();
  return answer.pullRequest.closingIssuesReferences.nodes
    .filter((issue) => issue.repository.nameWithOwner.toLowerCase() === here)
    .map((issue) => issue.number);
}

export function errorsAfterMerge(refs, states, closing, { tablesChanged }) {
  const after = new Map([...states, ...closing.filter((number) => states.has(number)).map((number) => [number, "CLOSED"])]);
  return closedIssueErrors(tablesChanged ? refs : new Map([...refs].filter(([number]) => closing.includes(number))), after);
}

export async function issueStates(numbers, options) {
  const states = new Map();
  for (let at = 0; at < numbers.length; at += ISSUES_PER_QUERY) {
    const batch = numbers.slice(at, at + ISSUES_PER_QUERY);
    const fields = batch.map((number) => `i${number}: issue(number: ${number}) { state }`).join(" ");
    const answer = await ask(fields, options);
    for (const number of batch) {
      const issue = answer[`i${number}`];
      if (issue) states.set(number, issue.state);
    }
  }
  return states;
}

export async function checkOpenIssues({ refs = trackedIssueRefs(), repository, token, pullRequest = null, tablesChanged = true, request = fetch, clock = {} }) {
  const options = { repository, token, request, waiting: quota.waitForTheLimit(clock) };
  if (tablesChanged) {
    const [states, closing] = await Promise.all([
      issueStates([...refs.keys()], options),
      pullRequest ? issuesClosedBy(pullRequest, options) : [],
    ]);
    return errorsAfterMerge(refs, states, closing, { tablesChanged: true });
  }
  const closing = pullRequest ? await issuesClosedBy(pullRequest, options) : [];
  const overlapping = [...new Set(closing.filter((number) => refs.has(number)))];
  const states = overlapping.length > 0 ? await issueStates(overlapping, options) : new Map();
  return errorsAfterMerge(refs, states, closing, { tablesChanged: false });
}

async function main() {
  const token = process.env.GH_TOKEN;
  if (!token) {
    console.error("parity-open-issues: set GH_TOKEN to a token that can read issues");
    process.exitCode = 2;
    return;
  }
  const refs = trackedIssueRefs();
  const repository = process.env.GITHUB_REPOSITORY ?? "ardia-browser/ardia";
  const pullRequest = Number(process.env.PR_NUMBER) || null;
  const tablesChanged = process.env.TABLES_CHANGED !== "false";
  const errors = await checkOpenIssues({ refs, repository, token, pullRequest, tablesChanged });
  for (const error of errors) console.error(`parity-open-issues: ${error}`);
  if (errors.length > 0) process.exitCode = 1;
  else console.log(`parity-open-issues: ok (${refs.size} open issues)`);
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) await main();
