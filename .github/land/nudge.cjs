const FRESH_MS = 5 * 60 * 1000;
const SHEPHERD_WORKFLOW = "maintenance.yml";

const LAND_STAMP = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}/;

function boardAgeMs(boardGeneratedAt, now) {
  if (typeof boardGeneratedAt !== "string" || !LAND_STAMP.test(boardGeneratedAt)) return null;
  const generated = Date.parse(`${boardGeneratedAt.slice(0, 19)}Z`);
  return Number.isFinite(generated) ? now - generated : null;
}

function describeAge(age) {
  if (age === null) return "missing or unreadable";
  if (age < 0) return `dated ${Math.round(-age / 60000)} min in the future`;
  return `${Math.round(age / 60000)} min old`;
}

async function run({ github, context, core, boardGeneratedAt, now = Date.now() }) {
  const age = boardAgeMs(boardGeneratedAt, now);
  if (age !== null && age > -FRESH_MS && age < FRESH_MS) {
    core.info(`The PR board was generated ${Math.round(Math.max(age, 0) / 1000)} s ago, fresh enough: nothing to nudge.`);
    return { action: "fresh", age };
  }
  const { owner, repo } = context.repo;
  const ref = context.payload?.repository?.default_branch;
  if (!ref) throw new Error("The event doesn't name the repository's default branch");
  const since = new Date(now - FRESH_MS).toISOString();
  const { data } = await github.rest.actions.listWorkflowRuns({ owner, repo, workflow_id: SHEPHERD_WORKFLOW, created: `>=${since}`, per_page: 1 });
  const recent = (data.workflow_runs || [])[0];
  if (recent) {
    core.info(`The PR board is ${describeAge(age)}, but shepherd run ${recent.id} (${recent.status}) started in the last 5 minutes: nothing to nudge.`);
    return { action: "running", age, runId: recent.id };
  }
  await github.rest.actions.createWorkflowDispatch({ owner, repo, workflow_id: SHEPHERD_WORKFLOW, ref });
  core.info(`The PR board is ${describeAge(age)} and no shepherd run started in the last 5 minutes: dispatched ${SHEPHERD_WORKFLOW} on ${ref}.`);
  return { action: "dispatched", age };
}

module.exports = { FRESH_MS, SHEPHERD_WORKFLOW, boardAgeMs, run };
