import { execFile, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import test from "node:test";
import { endCiStatusWatchers, scratchFolder } from "../../lib/ci-status-watchers.mjs";

export const execute = promisify(execFile);
export const scratch = scratchFolder("ci-status-test-");
test.after(async () => {
  await endCiStatusWatchers(scratch);
  rmSync(scratch, { recursive: true, force: true });
});
export const ciStatus = join(scratch, "ci-status");
copyFileSync(join(dirname(fileURLToPath(import.meta.url)), "ci-status"), ciStatus);
export const code = createHash("sha1").update(readFileSync(ciStatus)).digest("hex").slice(0, 12);
export const cacheOf = (env) => join(env.AC_CI_CACHE, `example--repo@${code}`);
export const bin = join(scratch, "bin");
mkdirSync(bin);
writeFileSync(
  join(bin, "gh"),
  `#!/bin/bash
echo "$*" >> "$FAKE_GH_LOG"
[ -z "$FAKE_GH_PARENT_LOG" ] || echo "$PPID" >> "$FAKE_GH_PARENT_LOG"
[ -n "$FAKE_GH_DOWN" ] && { [ -z "$FAKE_GH_DOWN_STATUS" ] || printf 'HTTP/2.0 %s\\r\\n\\r\\n{}' "$FAKE_GH_DOWN_STATUS"; echo "\${FAKE_GH_DOWN_MESSAGE:-HTTP 403: API rate limit exceeded}" >&2; exit "\${FAKE_GH_DOWN_EXIT:-1}"; }
[ -n "$FAKE_GH_REFUSE" ] && case "$*" in *"$FAKE_GH_REFUSE"*)
  [ -z "$FAKE_GH_REFUSED_RESET" ] || printf 'HTTP/2.0 401 Unauthorized\\r\\nX-Ratelimit-Remaining: 0\\r\\nX-Ratelimit-Reset: %s\\r\\n\\r\\n{}' "$FAKE_GH_REFUSED_RESET"
  echo "gh: Bad credentials (HTTP 401)" >&2
  exit 1 ;;
esac
{ [ "$GH_TOKEN" = "expired" ] || [ -e "$FAKE_DIR/expired-$GH_TOKEN" ]; } && { echo "gh: Bad credentials (HTTP 401)" >&2; exit 1; }
[ -n "$FAKE_GH_LISTS_DOWN" ] && case "$*" in *"actions/runs?status=$FAKE_GH_LISTS_DOWN"*) echo "gh: Server Error (HTTP 502)" >&2; exit 1 ;; esac
[ -n "$FAKE_GH_SPENT_UNTIL" ] && { printf 'HTTP/2.0 403 Forbidden\\r\\nX-Ratelimit-Remaining: 0\\r\\nX-Ratelimit-Reset: %s\\r\\n\\r\\n{"message":"API rate limit exceeded"}' "$FAKE_GH_SPENT_UNTIL"; echo "gh: API rate limit exceeded (HTTP 403)" >&2; exit 1; }
[ -n "$FAKE_GH_SLOW" ] && sleep "$FAKE_GH_SLOW"
[ -n "$FAKE_GH_SILENT" ] && exit 1
case "$*" in *"/logs -i") [ -n "$FAKE_GH_LOG_SLOW" ] && sleep "$FAKE_GH_LOG_SLOW" ;; *"actions/jobs/"*) [ -n "$FAKE_GH_JOB_SLOW" ] && sleep "$FAKE_GH_JOB_SLOW" ;; esac
case "$*" in "api graphql"*) [ -n "$FAKE_GH_GRAPHQL_DOWN" ] && { echo "gh: API rate limit already exceeded for user ID 1." >&2; exit 1; } ;; esac
[ "$*" = "api rate_limit" ] && { echo '{"resources":{"core":{"remaining":4000,"reset":0},"graphql":{"remaining":0,"reset":'$(( $(date +%s) + 3600 ))'}}}'; exit 0; }
case "$*" in
  "api graphql"*"repo:other/repo"*) cat "$FAKE_GRAPHQL_OTHER" ;;
  "api graphql"*) cat "$FAKE_GRAPHQL"; [ -z "$(grep -F '"errors":[{' "$FAKE_GRAPHQL")" ] || { echo "gh: GraphQL answered with errors" >&2; exit 1; } ;;
  *"actions/runs?status=queued&per_page=100"*) cat "$FAKE_DIR/runs-queued.json" ;;
  *"actions/runs?status=in_progress&per_page=100"*) cat "$FAKE_DIR/runs-in_progress.json" ;;
  *"actions/jobs/"*"/logs"*)
    all="$*"; id=\${all#*actions/jobs/}; id=\${id%%/*}
    [ -f "$FAKE_DIR/job-$id.log" ] || { printf 'HTTP/2.0 404 Not Found\r\n\r\n\xef\xbb\xbf<?xml version="1.0"?><Error><Code>BlobNotFound</Code></Error>'; echo "gh: HTTP 404" >&2; exit 1; }
    case " $* " in *" --allow-escape-sequences "*) ;; *) if grep -q $'\x1b' "$FAKE_DIR/job-$id.log"; then echo "the response contains terminal escape sequences; pass --allow-escape-sequences to output it anyway" >&2; exit 1; fi ;; esac
    printf 'HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n\r\n'; cat "$FAKE_DIR/job-$id.log" ;;
  *"actions/jobs/"[0-9]*) all="$*"; last=\${all% -i}; id=\${last##*/}; if [ -f "$FAKE_DIR/job-$id.json" ]; then cat "$FAKE_DIR/job-$id.json"; else echo "gh: Not Found (HTTP 404)" >&2; exit 1; fi ;;
  *"actions/runs/"[0-9]*) [ -n "$FAKE_GH_RUN_LIMIT" ] && { echo "gh: API rate limit exceeded for user ID 1. (HTTP 403)" >&2; exit 1; }; all="$*"; last=\${all% -i}; id=\${last##*/}; [ -f "$FAKE_DIR/run-$id.json" ] && cat "$FAKE_DIR/run-$id.json" || exit 1 ;;
  *) exit 1 ;;
esac
`,
);
chmodSync(join(bin, "gh"), 0o755);

export const counts = (pairs) => pairs.map(([state, count]) => ({ state, count }));
export function writeJson(file, value) {
  const staging = `${file}.tmp`;
  writeFileSync(staging, JSON.stringify(value));
  renameSync(staging, file);
}

export function pr(number, { state = "PENDING", checks = [["build", "IN_PROGRESS", null]], threads = [], more = false, moreThreads = false, title = `PR ${number}`, head = `${number}`.padEnd(40, "a"), fork = false, branch = `branch-${number}`, labels = undefined } = {}) {
  const every = checks.map(([name, status, conclusion, at = "2026-11-30T20:00:00Z", workflow = "CI"]) => ({
    __typename: "CheckRun",
    name,
    status,
    conclusion,
    detailsUrl: `https://example.invalid/${name}`,
    startedAt: at,
    completedAt: status === "COMPLETED" ? at : null,
    checkSuite: { workflowRun: { workflow: { name: workflow } } },
  }));
  const tally = {};
  const nodes = every.slice(0, 100);
  for (const node of every) {
    const key = node.status === "COMPLETED" ? node.conclusion : node.status;
    tally[key] = (tally[key] ?? 0) + 1;
  }
  return {
    number,
    title,
    headRefName: branch,
    isCrossRepository: fork,
    headRefOid: head,
    mergeStateStatus: "UNKNOWN",
    updatedAt: "2026-11-30T20:00:00Z",
    statusCheckRollup: { state, contexts: { checkRunCountsByState: counts(Object.entries(tally)), statusContextCountsByState: [], totalCount: every.length, pageInfo: { hasNextPage: more || every.length > 100 }, nodes }, newest: { nodes: every.slice(-100) } },
    ...(labels && { labels: { nodes: labels.map((name) => ({ name })) } }),
    reviewThreads: { pageInfo: { hasNextPage: moreThreads }, nodes: threads.map((isResolved) => ({ isResolved })) },
  };
}

export function fixture(t) {
  const dir = mkdtempSync(join(scratch, "case-"));
  const env = {
    ...process.env,
    PATH: `${bin}:${process.env.PATH}`,
    AC_CI_CACHE: join(dir, "cache"),
    AC_CI_REPO: "example/repo",
    AC_CI_POLL: "0.05",
    AC_CI_IDLE_EXIT: "4",
    AC_CI_SETTLE: "0",
    FAKE_DIR: dir,
    FAKE_GH_LOG: join(dir, "gh.log"),
    FAKE_GRAPHQL: join(dir, "graphql.json"),
    FAKE_GRAPHQL_OTHER: join(dir, "graphql-other.json"),
  };
  const setPrsIn = (file, prs) =>
    writeJson(
      file,
      {
        data: {
          rateLimit: { cost: 1, remaining: 4999 },
          recent: { nodes: prs },
          repository: Object.fromEntries(prs.map((p) => [`w${p.number}`, p])),
        },
      },
    );
  const setPartialAnswer = (prs, errors) => {
    const known = Object.fromEntries(prs.map((p) => [`w${p.number}`, p]));
    const missing = Object.fromEntries(errors.map((error) => [error.path[1], null]));
    writeJson(env.FAKE_GRAPHQL, { data: { rateLimit: { cost: 1, remaining: 4999 }, recent: { nodes: prs }, repository: { ...known, ...missing } }, errors });
  };
  const setPrs = (...prs) => setPrsIn(env.FAKE_GRAPHQL, prs);
  const setRuns = (...runs) => {
    for (const run of runs) writeJson(join(dir, `run-${run.id}.json`), run);
    for (const status of ["queued", "in_progress"]) writeJson(join(dir, `runs-${status}.json`), { workflow_runs: runs.filter((run) => run.status === status) });
  };
  const run = (args, extra = {}, cwd = undefined) => spawnSync(ciStatus, args, { env: { ...env, ...extra }, encoding: "utf8", timeout: 60_000, cwd });
  const calls = () => (existsSync(env.FAKE_GH_LOG) ? readFileSync(env.FAKE_GH_LOG, "utf8").split("\n").filter(Boolean) : []);
  t.after(() => endCiStatusWatchers(scratch));
  setPrs(pr(7));
  setRuns({ id: 900, name: "Maintenance", path: ".github/workflows/maintenance.yml", display_title: "agent-check x", status: "completed", conclusion: "success", event: "workflow_dispatch", head_branch: "main", html_url: "https://example.invalid/runs/900" });
  return { env, dir, setPrs, setPrsIn, setPartialAnswer, setRuns, run, calls };
}

export async function until(check, ms, what) {
  const deadline = Date.now() + ms;
  while (Date.now() < deadline) {
    if (check()) return;
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
  throw new Error(`timed out waiting for ${what}`);
}

export const graphqlCalls = (lines) => lines.filter((line) => line.startsWith("api graphql")).length;
