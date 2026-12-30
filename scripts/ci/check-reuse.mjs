import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";

const ACTIONS_APP_ID = 15368;
export const MAX_AGE_MS = 24 * 60 * 60 * 1000;

export const queryFor = (scopeJob) => `query($owner: String!, $name: String!, $number: Int!, $sha: GitObjectID!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      headRefOid baseRefName
      timelineItems(last: 1, itemTypes: [BASE_REF_CHANGED_EVENT, AUTOMATIC_BASE_CHANGE_SUCCEEDED_EVENT]) {
        nodes { ... on BaseRefChangedEvent { createdAt } ... on AutomaticBaseChangeSucceededEvent { createdAt } }
      }
    }
    object(oid: $sha) { ... on Commit {
      associatedPullRequests(first: 20) { totalCount nodes { number headRefOid } }
      checkSuites(first: 45, filterBy: { appId: ${ACTIONS_APP_ID} }) { totalCount nodes {
        createdAt
        workflowRun { databaseId event file { path } workflow { name } }
        checkRuns(first: 40, filterBy: { checkType: LATEST }) { totalCount nodes { name conclusion } }
        ready: checkRuns(first: 1, filterBy: { checkType: LATEST, checkName: "${scopeJob}" }) { ...Record }
        draft: checkRuns(first: 1, filterBy: { checkType: LATEST, checkName: "${scopeJob} (draft)" }) { ...Record }
      } }
    } }
  }
}
fragment Record on CheckRunConnection { nodes { annotations(first: 10) { nodes { title message } } } }`;

export const fingerprint = (covers) => createHash("sha256").update(JSON.stringify(covers)).digest("hex").slice(0, 16);

export const notice = (title, scopes, empty = "") => `::notice title=${title}::${scopes.map((entry) => entry.join("=")).join(" ") || empty}`;

function recorded(suite, title) {
  const notes = [...suite.ready.nodes, ...suite.draft.nodes].flatMap((check) => check.annotations.nodes).filter((note) => note.title === title);
  return notes.length === 1 ? Object.fromEntries(notes[0].message.trim().split(" ").map((entry) => entry.split("="))) : {};
}

const whole = (connection) => connection.totalCount <= connection.nodes.length && connection.nodes.every(Boolean);

export function earlierRuns({ repository, sha, number, defaultBranch, runId, now, workflow, workflowPath, title }) {
  const pull = repository.pullRequest;
  const { associatedPullRequests: pulls, checkSuites: suites } = repository.object;
  if (pull.headRefOid !== sha || pull.baseRefName !== defaultBranch || !whole(pulls) || !whole(suites)) return [];
  if (pulls.nodes.some((other) => other.headRefOid === sha && other.number !== number)) return [];
  const since = Math.max(now - MAX_AGE_MS, ...pull.timelineItems.nodes.map((item) => Date.parse(item.createdAt)));
  const named = suites.nodes.filter(({ workflowRun: run }) => run?.workflow.name === workflow && run.event === "pull_request" && run.databaseId !== runId);
  if (workflowPath && named.some(({ workflowRun: run }) => run.file?.path !== workflowPath)) return [];
  const runs = named
    .filter((suite) => Date.parse(suite.createdAt) > since)
    .map((suite) => ({ id: suite.workflowRun.databaseId, complete: whole(suite.checkRuns), checks: suite.checkRuns.nodes, scopes: recorded(suite, title) }))
    .sort((a, b) => b.id - a.id);
  return runs.every((run) => run.complete) ? runs : [];
}

export const newest = (runs, covers) => runs.find((run) => run.checks.some((check) => covers(check.name) && check.conclusion !== "SKIPPED"));

export function passed(run, names) {
  return names.every((name) => {
    const checks = run.checks.filter((check) => check.name === name);
    return checks.length > 0 && checks.every((check) => check.conclusion === "SUCCESS");
  });
}

export function lookUp(env, { workflow, workflowPath, scopeJob, title }) {
  const [owner, name] = env.GITHUB_REPOSITORY.split("/");
  const fields = Object.entries({ owner, name, sha: env.HEAD_SHA, query: queryFor(scopeJob) }).flatMap(([key, value]) => ["-f", `${key}=${value}`]);
  const { data } = JSON.parse(execFileSync("gh", ["api", "graphql", "-F", `number=${env.PR}`, ...fields], { encoding: "utf8", timeout: 30_000 }));
  return earlierRuns({
    workflow, workflowPath, title, repository: data.repository, sha: env.HEAD_SHA, number: Number(env.PR), defaultBranch: env.DEFAULT_BRANCH, runId: Number(env.GITHUB_RUN_ID), now: Date.now(),
  });
}

export function orRunEverything(what, main) {
  try {
    main();
  } catch (error) {
    console.log(`::warning::Could not record or look up ${what}, so passed jobs run again: ${String(error.message).split("\n")[0]}`);
  }
}
