const crypto = require("node:crypto");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const gate = require("./gate.cjs");
const { MERGED_FILES } = require("./json-merge.cjs");
const mergeMainModule = require("./merge-main.cjs");

const STALLED = "stalled";
const STALLED_SPEC = { name: STALLED, color: "fbca04", description: "Quiet for a while and not landing; the PR shepherd's note says why" };
const STALLED_MARKER = "<!-- ardia-land:stalled";
const MERGED_MARKER = "<!-- ardia-land:json-merged -->";
const RETARGET_MARKER = "<!-- ardia-land:retargeted -->";
const BOT = "github-actions[bot]";
const QUIET_MS = 30 * 60 * 1000;
const RECENT_MS = 3 * 24 * 60 * 60 * 1000;
const DAY_MS = 24 * 60 * 60 * 1000;
const MAX_FLAKY_DAYS = 14;
const MAX_JSON_MERGES = 5;
const MAX_FLAKE_RUNS = 10;
const MAX_NEW_FLAGS = 15;
const SIBLING_BATCH = 35;
const EXAMINED_KEEP = 500;
const BOARD_BRANCH = "pr-board";
const BOARD_FILE = "board.json";
const BOARD_VERSION = 1;
const BOARD_COMMIT_PREFIX = "PR board ";
const PAGE = 100;
const REREAD_MS = 60 * 60 * 1000;
const REREADS_PER_RUN = 20;
const TRUSTED = "vouch:trusted";
const LAND = "land";
const UNVOUCHED = "vouch:unvouched";
const DENOUNCED = "vouch:denounced";
const PR_EVENTS = new Set(["pull_request", "pull_request_target"]);
const LAND_WORKFLOW = "land.yml";
const ACTIVE_RUN_STATUSES = ["in_progress", "queued", "pending"];
const LAND_RUN_STALE_MS = 90 * 60 * 1000;
const LAND_RUN_LIST_PER_PAGE = 100;
const LAND_SINGLE_PR_EVENT = "pull_request_target";
const CONTEXT_CONCURRENCY = 5;
const MAX_WAKE_NUMBERS = 20;
const CACHES_WORKFLOW = "caches.yml";
const CACHE_USAGE_ROUTE = "GET /repos/{owner}/{repo}/actions/cache/usage";
const CACHE_DISPATCH_BYTES = 7.5e9;
const CACHE_URGENT_BYTES = 8.5e9;
const CACHE_PRUNE_COOLDOWN_MS = 30 * 60 * 1000;
const WINDOWS_WORKFLOW = "windows.yml";
const WINDOWS_APP_CACHE_MARKER = "windows-app-cache-saved";
const WINDOWS_APP_CACHE_MAX_AGE_MS = 45 * 60 * 1000;
const FLAKY_PATH = path.join(__dirname, "flaky.json");
const OWNER_PATH = path.join(__dirname, "..", "OWNER.td");
const RULES = ["gate.cjs", "ui-surface.cjs", "shepherd.cjs"].map((name) => fs.readFileSync(path.join(__dirname, name), "utf8")).join("\n");

const HEADER_FIELDS = `
  number title url updatedAt isDraft isCrossRepository locked headRefName headRefOid baseRefName baseRefOid mergeable state
  author { login } autoMergeRequest { enabledAt }
  reviewThreads(first: 100) { totalCount nodes { isResolved } }
  statusCheckRollup { state contexts { checkRunCountsByState { state count } statusContextCountsByState { state count } } }`;

const BOARD_QUERY = `query($owner: String!, $name: String!, $cursor: String) {
  ${gate.BUDGET_FIELDS}
  repository(owner: $owner, name: $name) {
    autoMergeAllowed
    defaultBranchRef { name target { oid } }
    pullRequests(states: OPEN, first: ${PAGE}, after: $cursor, orderBy: { field: UPDATED_AT, direction: DESC }) {
      pageInfo { hasNextPage endCursor }
      nodes { ${HEADER_FIELDS} }
    }
  }
}`;

const STALLED_QUERY = `query($owner: String!, $name: String!) {
  ${gate.BUDGET_FIELDS}
  repository(owner: $owner, name: $name) { pullRequests(states: OPEN, labels: ["${STALLED}"], first: 100) { nodes { ${HEADER_FIELDS} } } }
}`;

function describe(header, pull) {
  const threads = pull.reviewThreads;
  const read = threads.nodes.filter(Boolean);
  const unread = Math.max(0, (threads.totalCount || 0) - read.length);
  return {
    ...pull,
    title: header.title,
    url: header.url,
    crossRepo: Boolean(header.isCrossRepository),
    locked: Boolean(header.locked),
    branch: header.headRefName,
    base: pull.baseRefName,
    mergeable: pull.head === header.headRefOid ? header.mergeable : "UNKNOWN",
    author: (header.author && header.author.login) || "",
    autoMerge: Boolean(header.autoMergeRequest),
    threads: read.filter((thread) => !thread.isResolved).length + unread,
  };
}

function headerPrint(header, rules = RULES) {
  return crypto.createHash("sha256").update(rules).update(JSON.stringify({ ...header, mergeable: null })).digest("hex").slice(0, 16);
}

function remembered(header, entry) {
  const pull = {
    ...header,
    head: header.headRefOid,
    baseOid: header.baseRefOid || "",
    labels: entry.labels,
    suites: [],
    contexts: [{ kind: "check", id: 0, app: "github-actions", name: gate.GATE, status: "COMPLETED", conclusion: "FAILURE" }],
    verdict: { state: entry.gate, reasons: entry.gateReasons },
  };
  return { ...describe(header, pull), threads: entry.threads };
}

function judge(pr) {
  return pr.verdict || gate.evaluate(pr);
}

function readInFull(pull, resolved) {
  const { codex, coderabbit } = resolved;
  const threadsKnown = Boolean(coderabbit) && (coderabbit.complete || coderabbit.unresolved > 0 || Boolean(coderabbit.unnamed || coderabbit.after));
  const factsKnown = [resolved.issue, pull.visual, pull.uiSurface].every((fact) => fact && fact.state !== "unknown");
  return Boolean(pull.complete && pull.labelsComplete && pull.suitesComplete && codex && codex.complete) && threadsKnown && factsKnown;
}

function rememberable(pr, siblings, verdict) {
  return Boolean(pr.print && pr.readAt) && siblings.length === 1 && !pr.labels.includes(LAND) && verdict.state === "failure" && gateStateMatches(verdict, gate.latestGateRun(pr.contexts));
}

function untracked(pr) {
  const labels = new Set(pr.labels);
  return pr.isDraft || !labels.has(LAND) || labels.has(gate.HOLD) || labels.has(DENOUNCED) || labels.has(UNVOUCHED);
}

function stalledReasons(pr, verdict, defaultBranch, jsonAttempt, { team = null, autoMergeAllowed = true } = {}) {
  if (untracked(pr) || (team && !team.has(pr.author))) return null;
  if (pr.justMerged) return [];
  const reasons = [];
  if (pr.base !== defaultBranch) reasons.push(`Based on \`${pr.base}\`, not \`${defaultBranch}\`: land or retarget its base first`);
  if (pr.mergeable === "CONFLICTING") {
    const handMerge = jsonAttempt && jsonAttempt.outcome === "refused" ? ` (the JSON merge stopped: ${jsonAttempt.detail})` : "";
    reasons.push(`Conflicts with \`${pr.base}\`: merge it and push${handMerge}`);
  }
  if (pr.threads) reasons.push(`${pr.threads} unresolved review thread${pr.threads === 1 ? "" : "s"}`);
  if (verdict.state === "failure") reasons.push(...verdict.reasons);
  if (verdict.state === "pending") reasons.push(...verdict.reasons.map((reason) => `Still waiting: ${reason}`));
  if (verdict.state === "success" && autoMergeAllowed && !pr.autoMerge && !reasons.length) reasons.push(`Green, but auto-merge is off: run \`scripts/agent/land ${pr.number}\``);
  return reasons;
}

function reasonsKey(reasons) {
  return crypto.createHash("sha256").update(reasons.join("\n")).digest("hex").slice(0, 12);
}

function stalledBody(pr, reasons, key, now) {
  const quiet = Math.round((now - Date.parse(pr.updatedAt)) / 60000);
  return [
    `${STALLED_MARKER} key=${key} -->`,
    `**Stalled:** quiet for ${quiet} min and not landing:`,
    "",
    ...reasons.map((reason) => `- ${reason}`),
    "",
    `This note updates itself and goes away once nothing holds the PR. \`scripts/agent/land --watch ${pr.number}\` waits on it.`,
  ].join("\n");
}

function stalledPlan(pr, reasons, previous, now) {
  const labeled = pr.labels.includes(STALLED);
  if (!reasons || !reasons.length) return labeled || previous ? { action: "clear" } : { action: "none" };
  if (pr.locked) return { action: "none" };
  const key = reasonsKey(reasons);
  if (labeled && previous && previous.key === key) return { action: "none" };
  if (now - Date.parse(pr.updatedAt) < QUIET_MS) return { action: "none" };
  return { action: "flag", key, body: stalledBody(pr, reasons, key, now) };
}

function parseTeam(text) {
  return new Set(text.split("\n").map((line) => line.trim()).filter((line) => line && !line.startsWith("#") && !line.startsWith("-")).map((line) => line.split(/\s+/)[0]));
}

function loadTeam() {
  return parseTeam(fs.readFileSync(OWNER_PATH, "utf8"));
}

function validateFlaky(entries, now = Date.now()) {
  if (!Array.isArray(entries)) throw new Error("flaky.json must hold a list");
  const active = [];
  const expired = [];
  entries.forEach((entry, index) => {
    const where = `flaky.json entry ${index + 1}`;
    if (!entry || typeof entry !== "object") throw new Error(`${where} isn't an object`);
    if (!Number.isInteger(entry.issue) || entry.issue <= 0) throw new Error(`${where} needs the open issue that tracks the flake`);
    if (typeof entry.workflow !== "string" || !entry.workflow) throw new Error(`${where} needs its workflow name`);
    if (entry.job !== undefined && (typeof entry.job !== "string" || !entry.job)) throw new Error(`${where} has an empty job name`);
    if (typeof entry.pattern !== "string" || entry.pattern.length < 8) throw new Error(`${where} needs a pattern of at least 8 characters`);
    new RegExp(entry.pattern);
    const added = Date.parse(entry.added);
    const expires = Date.parse(entry.expires);
    if (!Number.isFinite(added) || !Number.isFinite(expires)) throw new Error(`${where} needs added and expires dates`);
    if (expires - added > MAX_FLAKY_DAYS * DAY_MS || expires < added) throw new Error(`${where} expires more than ${MAX_FLAKY_DAYS} days after it was added`);
    (expires + DAY_MS > now ? active : expired).push(entry);
  });
  return { active, expired };
}

function loadFlaky(now) {
  return validateFlaky(JSON.parse(fs.readFileSync(FLAKY_PATH, "utf8")), now);
}

function matchFlake(entries, workflow, job, log) {
  return entries.find((entry) => entry.workflow === workflow && (!entry.job || entry.job === job) && new RegExp(entry.pattern, "m").test(log)) || null;
}

function failedRuns(prs, examined) {
  const runs = new Map();
  for (const pr of prs) {
    if (untracked(pr)) continue;
    for (const context of gate.latestContexts(pr.contexts, pr.suites)) {
      if (context.kind !== "check" || context.app !== "github-actions" || !context.runId || !PR_EVENTS.has(context.event)) continue;
      if (context.status !== "COMPLETED" || !["FAILURE", "TIMED_OUT"].includes(context.conclusion)) continue;
      if (examined.includes(String(context.runId)) || runs.has(context.runId)) continue;
      runs.set(context.runId, { runId: context.runId, workflow: context.workflow, number: pr.number, head: pr.head });
    }
  }
  return [...runs.values()].slice(0, MAX_FLAKE_RUNS);
}

function mayConflictInMergedFiles(pr) {
  const files = pr && pr.files;
  if (!files || !Array.isArray(files.nodes)) return true;
  const info = files.pageInfo;
  if (!info || info.hasNextPage) return true;
  if (!files.nodes.every(Boolean)) return true;
  if (Number.isInteger(files.totalCount) && files.nodes.length < files.totalCount) return true;
  return files.nodes.some((file) => MERGED_FILES.includes(file.path));
}

function jsonCandidates(prs, tried, mainSha, defaultBranch) {
  const candidates = [];
  for (const pr of prs) {
    if (pr.mergeable !== "CONFLICTING" || pr.base !== defaultBranch || pr.crossRepo || untracked(pr) || !pr.labels.includes(TRUSTED)) continue;
    if (!mayConflictInMergedFiles(pr)) continue;
    const attempt = tried[pr.number];
    if (attempt && attempt.key === `${pr.head}:${mainSha}`) continue;
    candidates.push({ number: pr.number, branch: pr.branch, head: pr.head });
  }
  return candidates.slice(0, MAX_JSON_MERGES);
}

function mergedBasesQuery(bases) {
  const variables = {};
  const fields = bases.map((base, index) => {
    variables[`b${index}`] = `refs/heads/${base}`;
    return `b${index}: ref(qualifiedName: $b${index}) { target { oid } associatedPullRequests(states: MERGED, first: 5) { nodes { number baseRefName headRefOid headRepository { nameWithOwner } } } }`;
  });
  const declared = bases.map((_, index) => `$b${index}: String!`).join(", ");
  return { query: `query($owner: String!, $name: String!${declared ? `, ${declared}` : ""}) { ${gate.BUDGET_FIELDS} repository(owner: $owner, name: $name) { ${fields.join(" ")} } }`, variables };
}

function landedBases(bases, data, defaultBranch, repoName) {
  const landed = new Map();
  const repository = (data && data.repository) || {};
  bases.forEach((base, index) => {
    const ref = repository[`b${index}`];
    if (!ref || !ref.target || !ref.associatedPullRequests) return;
    const merged = ref.associatedPullRequests.nodes.some((node) => node && node.baseRefName === defaultBranch && node.headRefOid === ref.target.oid && node.headRepository && node.headRepository.nameWithOwner === repoName);
    if (merged) landed.set(base, ref.target.oid);
  });
  return landed;
}

function retargets(prs, landed, defaultBranch) {
  return prs.filter((pr) => pr.base !== defaultBranch && landed.has(pr.base));
}

function boardEntry(pr, verdict, reasons, flagged) {
  return {
    number: pr.number,
    title: pr.title,
    url: pr.url,
    author: pr.author,
    branch: pr.branch,
    head: pr.head,
    base: pr.base,
    draft: pr.isDraft,
    updatedAt: pr.updatedAt,
    gate: verdict.state,
    gateReasons: verdict.reasons,
    threads: pr.threads,
    mergeable: pr.mergeable,
    autoMerge: pr.autoMerge,
    labels: pr.labels,
    stalled: flagged ? reasons || [] : [],
  };
}

async function branchSha(github, repo, branch) {
  try {
    const { data } = await github.rest.git.getRef({ owner: repo.owner, repo: repo.repo, ref: `heads/${branch}` });
    return data.object.sha;
  } catch (error) {
    if (error.status === 404) return null;
    throw error;
  }
}

async function readState(github, repo) {
  const refSha = await branchSha(github, repo, BOARD_BRANCH);
  if (!refSha) return { state: {}, refSha: null, board: null };
  let board;
  try {
    const { data } = await github.rest.repos.getContent({ owner: repo.owner, repo: repo.repo, path: BOARD_FILE, ref: BOARD_BRANCH });
    board = JSON.parse(Buffer.from(data.content, "base64").toString("utf8"));
  } catch (error) {
    throw new Error(`${BOARD_BRANCH} exists but holds no readable ${BOARD_FILE} (${error.message}); refusing to overwrite a branch the shepherd didn't write`);
  }
  if (!board || board.version !== BOARD_VERSION || !board.state) throw new Error(`${BOARD_BRANCH} holds a board the shepherd doesn't know; refusing to overwrite it`);
  return { state: board.state, refSha, board };
}

async function writeBoard(github, repo, board, expectedSha) {
  const content = `${JSON.stringify(board, null, 1)}\n`;
  const { data: tree } = await github.rest.git.createTree({ owner: repo.owner, repo: repo.repo, tree: [{ path: BOARD_FILE, mode: "100644", type: "blob", content }] });
  const { data: commit } = await github.rest.git.createCommit({ owner: repo.owner, repo: repo.repo, message: `${BOARD_COMMIT_PREFIX}${board.generatedAt}`, tree: tree.sha, parents: [] });
  if (!expectedSha) {
    try {
      await github.rest.git.createRef({ owner: repo.owner, repo: repo.repo, ref: `refs/heads/${BOARD_BRANCH}`, sha: commit.sha });
    } catch (error) {
      if (error.status === 422) throw new Error(`${BOARD_BRANCH} appeared during this run; refusing to overwrite it`);
      throw error;
    }
    return;
  }
  const current = await branchSha(github, repo, BOARD_BRANCH);
  if (current !== expectedSha) throw new Error(`${BOARD_BRANCH} moved during this run; refusing to overwrite it`);
  await github.rest.git.updateRef({ owner: repo.owner, repo: repo.repo, ref: `heads/${BOARD_BRANCH}`, sha: commit.sha, force: true });
}

async function mapConcurrent(items, limit, worker) {
  const results = new Array(items.length);
  const width = Math.max(1, Math.min(limit, items.length));
  let next = 0;
  let failed = false;
  const workers = Array.from({ length: width }, async () => {
    while (!failed && next < items.length) {
      const index = next;
      next += 1;
      try {
        results[index] = await worker(items[index], index);
      } catch (error) {
        failed = true;
        throw error;
      }
    }
  });
  await Promise.all(workers);
  return results;
}

function holdReserve(github) {
  const refusal = gate.budgetRefusal(github);
  if (refusal) throw refusal;
  if (gate.budgetLow(github)) throw Object.assign(new Error("GitHub's GraphQL budget is under its reserve"), { lowBudget: true });
}

function holdingReserve(github) {
  const holding = Object.create(github);
  holding.graphql = async (query, variables) => {
    holdReserve(github);
    return github.graphql(query, variables);
  };
  return holding;
}

async function readNodes(github, repo, numbers, core) {
  const batches = [];
  for (let start = 0; start < numbers.length; start += gate.PULL_BATCH) batches.push(numbers.slice(start, start + gate.PULL_BATCH));
  const read = await mapConcurrent(batches, gate.BATCHES_AT_ONCE, (batch) => {
    holdReserve(github);
    return gate.readBatch(github, repo, batch, core);
  });
  return new Map(read.flat().map((node) => [node.number, node]));
}

async function readHeaders(github, repo, now) {
  let cursor = null;
  let branch = null;
  const headers = [];
  for (let page = 0; page < 50; page += 1) {
    const data = await github.graphql(BOARD_QUERY, { owner: repo.owner, name: repo.repo, cursor });
    if (page === 0) {
      const repository = data && data.repository;
      const branchRef = repository && repository.defaultBranchRef;
      if (!branchRef || !branchRef.name || !branchRef.target || !branchRef.target.oid) throw new Error("GitHub returned no repository default branch for the board");
      branch = { defaultBranch: branchRef.name, mainSha: branchRef.target.oid, autoMergeAllowed: Boolean(repository.autoMergeAllowed) };
    }
    const connection = gate.pullRequestsOf(data);
    const nodes = connection.nodes.filter(Boolean);
    const recent = nodes.filter((node) => now - Date.parse(node.updatedAt) <= RECENT_MS);
    headers.push(...recent);
    if (recent.length < nodes.length || !connection.pageInfo.hasNextPage) break;
    cursor = connection.pageInfo.endCursor;
  }
  const flagged = await github.graphql(STALLED_QUERY, { owner: repo.owner, name: repo.repo });
  headers.push(...((flagged && flagged.repository && flagged.repository.pullRequests.nodes) || []).filter(Boolean));
  return { ...branch, headers: [...new Map(headers.map((header) => [header.number, header])).values()] };
}

function unchangedPrs(headers, board, now) {
  const entries = new Map(((board && board.prs) || []).map((entry) => [entry.number, entry]));
  const reads = (board && board.state.reads) || {};
  const heads = new Map();
  for (const { headRefOid } of headers) heads.set(headRefOid, (heads.get(headRefOid) || 0) + 1);
  const known = [];
  for (const header of headers) {
    const [print, at] = String(reads[header.number] || "").split(":");
    const entry = entries.get(header.number);
    if (!entry || print !== headerPrint(header) || heads.get(header.headRefOid) > 1) continue;
    known.push({ ...remembered(header, entry), print, readAt: Number(at) });
  }
  const due = known.filter((pr) => !(now - pr.readAt < REREAD_MS)).sort((a, b) => a.readAt - b.readAt).slice(0, REREADS_PER_RUN);
  return new Map(known.filter((pr) => !due.includes(pr)).map((pr) => [pr.number, pr]));
}

async function readPrs(github, repo, now, visualCache, uiSurfaceCache, { board = null, core = null } = {}) {
  const { headers, ...branch } = await readHeaders(github, repo, now);
  const unchanged = unchangedPrs(headers, board, now);
  const nodes = await readNodes(github, repo, headers.map(({ number }) => number).filter((number) => !unchanged.has(number)), core);
  const issueCache = new Map();
  const prs = await mapConcurrent(headers, CONTEXT_CONCURRENCY, async (header) => {
    if (unchanged.has(header.number)) return unchanged.get(header.number);
    holdReserve(github);
    const node = nodes.get(header.number);
    const pull = (node && gate.pullFromSweepNode(node)) || (await gate.readPullContexts(github, repo, header.number));
    if (!pull) throw new Error(`#${header.number} couldn't be read`);
    if (pull.state !== "OPEN") return null;
    const resolved = await gate.resolveFacts(github, repo, describe(header, pull), issueCache, visualCache, uiSurfaceCache);
    return readInFull(pull, resolved) ? { ...resolved, print: headerPrint(header), readAt: now } : resolved;
  });
  return { prs: prs.filter(Boolean), ...branch };
}

async function siblingsOutsideRead(github, repo, prs, byHead, visualCache, uiSurfaceCache, core) {
  const greenHeads = [...byHead.keys()].filter((head) => /^[0-9a-f]{40}$/.test(head) && byHead.get(head).every((pr) => judge(pr).state === "success"));
  const numbers = new Map();
  const unread = new Set();
  for (let start = 0; start < greenHeads.length; start += SIBLING_BATCH) {
    const batch = greenHeads.slice(start, start + SIBLING_BATCH);
    const fields = batch.map((head, index) => `h${index}: object(oid: "${head}") { ... on Commit { associatedPullRequests(first: 20) { nodes { number state headRefOid } } } }`);
    const data = await github.graphql(`query($owner: String!, $name: String!) { ${gate.BUDGET_FIELDS} repository(owner: $owner, name: $name) { ${fields.join(" ")} } }`, { owner: repo.owner, name: repo.repo });
    const repository = data && data.repository;
    batch.forEach((head, index) => {
      const known = new Set(byHead.get(head).map((pr) => pr.number));
      const commit = repository && repository[`h${index}`];
      const nodes = commit && commit.associatedPullRequests && commit.associatedPullRequests.nodes;
      if (!Array.isArray(nodes) || !nodes.every(Boolean)) {
        unread.add(head);
        return;
      }
      const extra = nodes.filter((node) => node.state === "OPEN" && node.headRefOid === head && !known.has(node.number)).map((node) => node.number);
      if (extra.length) numbers.set(head, extra);
    });
  }
  const found = new Map();
  const nodes = await readNodes(github, repo, [...numbers.values()].flat(), core);
  const issueCache = new Map();
  for (const [head, extra] of numbers) {
    if (!extra.every((number) => nodes.has(number))) unread.add(head);
    const resolved = [];
    for (const node of extra.map((number) => nodes.get(number))) {
      if (!node || node.state !== "OPEN" || node.headRefOid !== head) continue;
      const { contexts, suites, complete, suitesComplete, ...facts } = gate.toPull(node, [], true);
      resolved.push(await gate.resolveFacts(github, repo, facts, issueCache, visualCache, uiSurfaceCache));
    }
    if (resolved.length) found.set(head, resolved);
  }
  return { found, unread };
}

async function readLandedBases(github, repo, prs, defaultBranch) {
  const bases = [...new Set(prs.map((pr) => pr.base).filter((base) => base !== defaultBranch))].slice(0, 50);
  if (!bases.length) return new Map();
  const { query, variables } = mergedBasesQuery(bases);
  return landedBases(bases, await github.graphql(query, { owner: repo.owner, name: repo.repo, ...variables }), defaultBranch, `${repo.owner}/${repo.repo}`);
}

async function readBoard(github, repo, now, visualCache, uiSurfaceCache, board, core) {
  github = holdingReserve(github);
  try {
    const read = await readPrs(github, repo, now, visualCache, uiSurfaceCache, { board, core });
    const byHead = new Map();
    for (const pr of read.prs) byHead.set(pr.head, [...(byHead.get(pr.head) || []), pr]);
    const siblings = await siblingsOutsideRead(github, repo, read.prs, byHead, visualCache, uiSurfaceCache, core);
    const landed = await readLandedBases(github, repo, read.prs, read.defaultBranch);
    holdReserve(github);
    return { ...read, byHead, siblings, landed };
  } catch (error) {
    if (!error.lowBudget && !gate.limitResetAt(error)) throw error;
    core.warning(`${error.message}: the board stays as it was, and a later run reads it after the reset`);
    return null;
  }
}

async function ownedStalledComment(github, repo, number, commentId) {
  if (!commentId) return null;
  try {
    const { data } = await github.rest.issues.getComment({ owner: repo.owner, repo: repo.repo, comment_id: commentId });
    const ours = data.user && data.user.login === BOT && (data.body || "").startsWith(STALLED_MARKER) && (data.issue_url || "").endsWith(`/issues/${number}`);
    return ours ? commentId : null;
  } catch (error) {
    if (error.status === 404) return null;
    throw error;
  }
}

async function findStalledComment(github, repo, number) {
  const comments = await github.paginate(github.rest.issues.listComments, { owner: repo.owner, repo: repo.repo, issue_number: number, per_page: 100 });
  const found = comments.filter((comment) => comment.user && comment.user.login === BOT && (comment.body || "").startsWith(STALLED_MARKER));
  return found.length ? found[found.length - 1].id : null;
}

async function stalledCommentId(github, repo, number, previous) {
  return (await ownedStalledComment(github, repo, number, previous && previous.commentId)) || (await findStalledComment(github, repo, number));
}

function isLockedError(error) {
  return Boolean(error && error.status === 403 && /issue is locked/i.test(String(error.message || "")));
}

async function applyStalled(github, repo, pr, plan, previous, core) {
  const params = { owner: repo.owner, repo: repo.repo, issue_number: pr.number };
  const ignoreMissingOrLocked = (error) => {
    if (error.status !== 404 && !isLockedError(error)) throw error;
  };
  if (plan.action === "clear") {
    if (pr.labels.includes(STALLED)) await github.rest.issues.removeLabel({ ...params, name: STALLED }).catch(ignoreMissingOrLocked);
    if (pr.locked) {
      core.info(`#${pr.number}: locked, keeping stalled note state until unlocked`);
      return previous || null;
    }
    const commentId = await stalledCommentId(github, repo, pr.number, previous);
    if (commentId) {
      try {
        await github.rest.issues.deleteComment({ owner: repo.owner, repo: repo.repo, comment_id: commentId });
      } catch (error) {
        if (isLockedError(error)) {
          core.info(`#${pr.number}: locked, keeping stalled note state until unlocked`);
          return previous || { key: "", commentId };
        }
        if (error.status !== 404) throw error;
      }
    }
    core.info(`#${pr.number}: no longer stalled`);
    return null;
  }
  if (pr.locked) {
    core.info(`#${pr.number}: locked, skipping stalled note`);
    return previous || null;
  }
  let commentId = await stalledCommentId(github, repo, pr.number, previous);
  try {
    if (commentId) await github.rest.issues.updateComment({ owner: repo.owner, repo: repo.repo, comment_id: commentId, body: plan.body });
    else commentId = (await github.rest.issues.createComment({ ...params, body: plan.body })).data.id;
  } catch (error) {
    if (!isLockedError(error)) throw error;
    core.info(`#${pr.number}: locked, skipping stalled note`);
    return previous || null;
  }
  if (!pr.labels.includes(STALLED)) {
    await github.rest.issues.addLabels({ ...params, labels: [STALLED] }).catch((error) => {
      if (!isLockedError(error)) throw error;
    });
  }
  core.info(`#${pr.number}: stalled (${plan.key})`);
  return { key: plan.key, commentId };
}

async function examineRun(github, repo, candidate, entries, dryRun) {
  const { data: runInfo } = await github.rest.actions.getWorkflowRun({ owner: repo.owner, repo: repo.repo, run_id: candidate.runId });
  if (!PR_EVENTS.has(runInfo.event) || runInfo.head_sha !== candidate.head) return {};
  if (runInfo.status !== "completed") return { later: true };
  if (runInfo.run_attempt > 1) return {};
  const jobs = await github.paginate(github.rest.actions.listJobsForWorkflowRun, { owner: repo.owner, repo: repo.repo, run_id: candidate.runId, filter: "latest", per_page: 100 });
  const failed = jobs.filter((job) => job.conclusion === "failure" || job.conclusion === "timed_out");
  if (!failed.length) return {};
  let matched = null;
  for (const job of failed) {
    const { data: log } = await github.rest.actions.downloadJobLogsForWorkflowRun({ owner: repo.owner, repo: repo.repo, job_id: job.id });
    const entry = matchFlake(entries, runInfo.name, job.name, String(log));
    if (!entry) return {};
    matched = matched || entry;
  }
  if (!dryRun) await github.rest.actions.reRunWorkflowFailedJobs({ owner: repo.owner, repo: repo.repo, run_id: candidate.runId });
  return { rerun: { runId: candidate.runId, number: candidate.number, issue: matched.issue, workflow: runInfo.name } };
}

async function rerunFlakes(github, repo, runs, entries, examined, core, dryRun, failures) {
  const rerun = [];
  for (const candidate of runs) {
    try {
      const outcome = await examineRun(github, repo, candidate, entries, dryRun);
      if (!dryRun && !outcome.later) examined.push(String(candidate.runId));
      if (outcome.rerun) {
        rerun.push(outcome.rerun);
        core.info(`#${candidate.number}: ${dryRun ? "would re-run" : "re-ran"} ${outcome.rerun.workflow} run ${candidate.runId}, a known flake (#${outcome.rerun.issue})`);
      }
    } catch (error) {
      failures.push(`flake check of run ${candidate.runId}: ${error.message}`);
    }
  }
  return rerun;
}

async function ensureLabel(github, repo, spec) {
  try {
    await github.rest.issues.getLabel({ owner: repo.owner, repo: repo.repo, name: spec.name });
  } catch (error) {
    if (error.status !== 404) throw error;
    await github.rest.issues.createLabel({ owner: repo.owner, repo: repo.repo, ...spec });
  }
}

async function fetchCacheUsage(github, repo) {
  const params = { owner: repo.owner, repo: repo.repo };
  if (typeof github.request === "function") return github.request(CACHE_USAGE_ROUTE, params);
  if (github.rest && github.rest.actions && typeof github.rest.actions.getActionsCacheUsage === "function") {
    return github.rest.actions.getActionsCacheUsage(params);
  }
  return null;
}

function cachePruneDue(bytes, now, lastPruneAt) {
  if (!Number.isFinite(bytes) || bytes <= CACHE_DISPATCH_BYTES) return false;
  if (bytes > CACHE_URGENT_BYTES) return true;
  const elapsed = now - Date.parse(lastPruneAt || "");
  return !(elapsed >= 0 && elapsed < CACHE_PRUNE_COOLDOWN_MS);
}

async function guardCacheUsage(github, repo, defaultBranch, core, dryRun, now = Date.now(), lastPruneAt = null) {
  try {
    const response = await fetchCacheUsage(github, repo);
    if (!response) {
      core.warning("cache usage guard: github.request is unavailable");
      return null;
    }
    const { data } = response;
    const bytes = Number(data && data.active_caches_size_in_bytes);
    if (!cachePruneDue(bytes, now, lastPruneAt)) return null;
    if (!dryRun) {
      await github.rest.actions.createWorkflowDispatch({ owner: repo.owner, repo: repo.repo, workflow_id: CACHES_WORKFLOW, ref: defaultBranch });
    }
    core.info(`Actions cache at ${(bytes / 1e9).toFixed(2)} GB (> ${CACHE_DISPATCH_BYTES / 1e9} GB): ${dryRun ? "would dispatch" : "dispatched"} ${CACHES_WORKFLOW} on ${defaultBranch}`);
    return { action: dryRun ? "would-prune-caches" : "prune-caches", bytes };
  } catch (error) {
    core.warning(`cache usage guard: ${error.message}`);
    return null;
  }
}

function withinWindowsAppCacheAge(stamp, now) {
  const age = now - Date.parse(stamp || "");
  return age >= 0 && age < WINDOWS_APP_CACHE_MAX_AGE_MS;
}

function windowsAppCacheDue(artifacts, defaultBranch, now, lastBuildAt) {
  const saved = artifacts
    .filter(({ workflow_run: from }) => from && from.head_branch === defaultBranch && from.head_repository_id === from.repository_id)
    .map((artifact) => artifact.created_at);
  return ![...saved, lastBuildAt].some((stamp) => withinWindowsAppCacheAge(stamp, now));
}

async function keepWindowsAppCache(github, repo, defaultBranch, core, dryRun, clock = Date.now, lastBuildAt = null) {
  try {
    const { data } = await github.rest.actions.listArtifactsForRepo({ owner: repo.owner, repo: repo.repo, name: WINDOWS_APP_CACHE_MARKER, per_page: 100 });
    if (!windowsAppCacheDue(data.artifacts, defaultBranch, clock(), lastBuildAt)) return null;
    const { data: history } = await github.rest.actions.listWorkflowRuns({ owner: repo.owner, repo: repo.repo, workflow_id: WINDOWS_WORKFLOW, branch: defaultBranch, event: "workflow_dispatch", per_page: 1 });
    const observedAt = clock();
    if (history.workflow_runs.some((build) => withinWindowsAppCacheAge(build.created_at, observedAt))) return null;
    if (!dryRun) {
      await github.rest.actions.createWorkflowDispatch({ owner: repo.owner, repo: repo.repo, workflow_id: WINDOWS_WORKFLOW, ref: defaultBranch, inputs: { build: "x64-app" } });
    }
    core.info(`Nothing saved the Windows app cache in ${WINDOWS_APP_CACHE_MAX_AGE_MS / 60000} minutes: ${dryRun ? "would dispatch" : "dispatched"} ${WINDOWS_WORKFLOW} on ${defaultBranch}`);
    return { action: dryRun ? "would-build-windows-app" : "build-windows-app" };
  } catch (error) {
    core.warning(`Windows app cache: ${error.message}`);
    return null;
  }
}

async function keepCaches(github, repo, defaultBranch, core, dryRun, now, clock, state) {
  const prune = await guardCacheUsage(github, repo, defaultBranch, core, dryRun, now, state.cachePruneAt);
  const build = await keepWindowsAppCache(github, repo, defaultBranch, core, dryRun, clock, state.windowsAppBuildAt);
  const stamp = new Date(now).toISOString();
  return {
    actions: [prune, build].filter(Boolean),
    stamps: { cachePruneAt: prune ? stamp : state.cachePruneAt, windowsAppBuildAt: build ? stamp : state.windowsAppBuildAt },
  };
}

function gateStateMatches(verdict, previous) {
  if (!previous) return false;
  if (verdict.state === "pending") return previous.status !== "COMPLETED";
  const conclusion = previous.conclusion ? previous.conclusion.toLowerCase() : "";
  return previous.status === "COMPLETED" && conclusion === verdict.state;
}

function pickLandWakeTarget(prs, byHead, unseenSiblings, rawVerdicts, rerunNumbers = new Set()) {
  const seen = new Set();
  const candidates = [];
  for (const pr of prs) {
    if (!pr || pr.justMerged || !pr.head || seen.has(pr.head)) continue;
    seen.add(pr.head);
    const group = byHead.get(pr.head) || [pr];
    const extra = unseenSiblings.get(pr.head) || [];
    const numbers = [...new Set([...group, ...extra].map((item) => item.number))].sort((a, b) => a - b).slice(0, MAX_WAKE_NUMBERS);
    const verdict = rawVerdicts.get(pr.head);
    if (!verdict) continue;
    const headContexts = group.flatMap((sibling) => sibling.contexts || []);
    const previous = gate.latestGateRun(headContexts);
    const drifted = !gateStateMatches(verdict, previous);
    const hasLand = group.some((sibling) => sibling.labels.includes(LAND));
    const rerun = group.some((sibling) => rerunNumbers.has(sibling.number));
    if (hasLand && drifted) candidates.push({ priority: 0, head: pr.head, numbers, reason: "drifted" });
    else if (hasLand && (verdict.state === "pending" || rerun)) candidates.push({ priority: 1, head: pr.head, numbers, reason: rerun ? "rerun" : "pending" });
    else if (drifted) candidates.push({ priority: 2, head: pr.head, numbers, reason: "drifted" });
  }
  candidates.sort((a, b) => a.priority - b.priority);
  return candidates[0] || null;
}

function isFreshActiveRun(run, now) {
  if (!run) return false;
  const stamp = run.run_started_at || run.created_at;
  if (!stamp) return true;
  const started = Date.parse(stamp);
  if (!Number.isFinite(started)) return true;
  return now - started <= LAND_RUN_STALE_MS;
}

async function wakeLand(github, repo, defaultBranch, target, core, dryRun, now = Date.now()) {
  if (!target) return null;
  try {
    const actionsApi = github && github.rest && github.rest.actions;
    if (!actionsApi || typeof actionsApi.listWorkflowRuns !== "function" || typeof actionsApi.createWorkflowDispatch !== "function") {
      core.warning("land wake: github.rest.actions is unavailable");
      return null;
    }
    for (const status of ACTIVE_RUN_STATUSES) {
      const { data } = await actionsApi.listWorkflowRuns({
        owner: repo.owner,
        repo: repo.repo,
        workflow_id: LAND_WORKFLOW,
        status,
        per_page: LAND_RUN_LIST_PER_PAGE,
      });
      const active = ((data && data.workflow_runs) || []).find((run) => run && run.event !== LAND_SINGLE_PR_EVENT && isFreshActiveRun(run, now));
      if (active) {
        core.info(`Land sweep ${active.id} (${active.status || status}) is already active: nothing to wake for ${target.head.slice(0, 9)}.`);
        return null;
      }
    }
    if (!dryRun) {
      await actionsApi.createWorkflowDispatch({
        owner: repo.owner,
        repo: repo.repo,
        workflow_id: LAND_WORKFLOW,
        ref: defaultBranch,
        inputs: { sha: target.head, numbers: target.numbers.join(",") },
      });
    }
    core.info(`Land wake (${target.reason}) for ${target.numbers.map((number) => `#${number}`).join(",")} at ${target.head.slice(0, 9)}: ${dryRun ? "would dispatch" : "dispatched"} ${LAND_WORKFLOW} on ${defaultBranch}`);
    return { action: dryRun ? "would-wake-land" : "wake-land", head: target.head, numbers: target.numbers, reason: target.reason };
  } catch (error) {
    core.warning(`land wake: ${error.message}`);
    return null;
  }
}

async function stillMergeable(github, repo, candidate, defaultBranch) {
  const { data } = await github.rest.pulls.get({ owner: repo.owner, repo: repo.repo, pull_number: candidate.number });
  const labels = (data.labels || []).map((item) => item.name);
  const vetoed = [gate.HOLD, UNVOUCHED, DENOUNCED].some((name) => labels.includes(name));
  return data.state === "open" && !data.draft && data.head.sha === candidate.head && data.base.ref === defaultBranch && !vetoed && labels.includes(TRUSTED) && labels.includes(LAND);
}

async function run({ github, context, core, now: startedAt, clock = startedAt === undefined ? Date.now : () => startedAt, appToken = process.env.LAND_APP_TOKEN || "", dryRun = false, mergeCandidates = mergeMainModule.mergeCandidates }) {
  const now = startedAt ?? clock();
  github = gate.watchBudget(gate.tolerateIpAllowList(github, (message) => core.warning(message)));
  const repo = context.repo;
  const repoName = `${repo.owner}/${repo.repo}`;
  const failures = [];
  const attempt = async (label, action) => {
    try {
      return await action();
    } catch (error) {
      failures.push(`${label}: ${error.message}`);
      core.warning(`${label}: ${error.message}`);
      return undefined;
    }
  };
  const { state, refSha, board: lastBoard } = await readState(github, repo);
  const stalledState = { ...(state.stalled || {}) };
  const tried = { ...(state.jsonTried || {}) };
  const visualCache = { ...(state.visualByHead || {}) };
  const uiSurfaceCache = { ...(state.uiSurfaceByHead || {}) };
  const examined = [...(state.examinedRuns || [])];
  const read = await readBoard(github, repo, now, visualCache, uiSurfaceCache, lastBoard, core);
  if (!read) {
    const kept = await keepCaches(github, repo, (lastBoard && lastBoard.defaultBranch) || "main", core, dryRun, now, clock, state);
    if (kept.actions.length && lastBoard && !dryRun) await writeBoard(github, repo, { ...lastBoard, state: { ...state, ...kept.stamps } }, refSha);
    return lastBoard;
  }
  const { prs, defaultBranch, mainSha, autoMergeAllowed, byHead, landed } = read;
  const { found: unseenSiblings, unread: unreadHeads } = read.siblings;
  const team = loadTeam();
  const rawVerdicts = new Map();
  const verdicts = new Map(
    prs.map((pr) => {
      const known = byHead.get(pr.head).map((sibling) => [sibling.number, judge(sibling)]);
      const unseen = (unseenSiblings.get(pr.head) || []).map((sibling) => [sibling.number, gate.evaluate({ ...pr, ...sibling })]);
      const hidden = unreadHeads.has(pr.head) ? [[pr.number, { state: "pending", reasons: [`${gate.HEAD_UNREAD}: GitHub hid a pull request that shares this head`] }]] : [];
      const headContexts = byHead.get(pr.head).flatMap((sibling) => sibling.contexts);
      const combined = gate.combineVerdicts([...known, ...unseen, ...hidden]);
      rawVerdicts.set(pr.head, combined);
      return [pr.number, gate.confirmedVerdict(combined, headContexts)];
    }),
  );
  const actions = [];

  for (const pr of retargets(prs, landed, defaultBranch)) {
    if (dryRun) {
      actions.push({ number: pr.number, action: "retarget", from: pr.base });
      continue;
    }
    await attempt(`retarget #${pr.number}`, async () => {
      const { data: current } = await github.rest.pulls.get({ owner: repo.owner, repo: repo.repo, pull_number: pr.number });
      if (current.state !== "open" || current.base.ref !== pr.base) return;
      if ((await branchSha(github, repo, pr.base)) !== landed.get(pr.base)) return;
      await github.rest.pulls.update({ owner: repo.owner, repo: repo.repo, pull_number: pr.number, base: defaultBranch });
      await github.rest.issues.createComment({ owner: repo.owner, repo: repo.repo, issue_number: pr.number, body: `${RETARGET_MARKER}\n\`${pr.base}\` already landed in \`${defaultBranch}\`, so this PR now targets \`${defaultBranch}\`. Merge \`${defaultBranch}\` into it if GitHub shows conflicts from the squashed base.` }).catch((error) => {
        if (!isLockedError(error)) throw error;
      });
      actions.push({ number: pr.number, action: "retarget", from: pr.base });
      pr.base = defaultBranch;
    });
  }

  const rerunNumbers = new Set();
  const flaky = loadFlaky(now);
  if (flaky.expired.length) core.warning(`Expired flaky.json entries, no longer retried: ${flaky.expired.map((entry) => `#${entry.issue}`).join(", ")}`);
  if (flaky.active.length) {
    const rerun = await rerunFlakes(github, repo, failedRuns(prs, examined), flaky.active, examined, core, dryRun, failures);
    for (const item of rerun) {
      rerunNumbers.add(item.number);
      actions.push({ number: item.number, action: dryRun ? "would-rerun" : "rerun", runId: item.runId, issue: item.issue });
    }
  }

  const candidates = jsonCandidates(prs, tried, mainSha, defaultBranch);
  if (candidates.length && (appToken || dryRun)) {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), "land-merge-"));
    try {
      const results = await mergeCandidates({
        candidates,
        remote: `https://github.com/${repoName}.git`,
        token: dryRun ? "" : appToken,
        defaultBranch,
        root,
        dryRun,
        confirm: (candidate) => stillMergeable(github, repo, candidate, defaultBranch),
      });
      for (const result of results) {
        if (!dryRun && mergeMainModule.isFinal(result)) tried[result.number] = { key: `${result.head}:${result.mainSha || mainSha}`, outcome: result.outcome, detail: result.detail || "" };
        if (result.outcome === "error") failures.push(`JSON merge #${result.number}: ${result.detail}`);
        actions.push({ number: result.number, action: `json-${result.outcome}`, detail: result.detail || "" });
        if (result.outcome === "merged") {
          const merged = prs.find((pr) => pr.number === result.number);
          if (merged) {
            Object.assign(merged, { head: result.head, mergeable: "UNKNOWN", contexts: [], suites: [], justMerged: true });
            verdicts.set(merged.number, { state: "pending", reasons: [`The shepherd merged ${defaultBranch} into this branch; checks start on ${result.head.slice(0, 9)}`] });
          }
          await attempt(`merge note #${result.number}`, () =>
            github.rest.issues.createComment({
              owner: repo.owner,
              repo: repo.repo,
              issue_number: result.number,
              body: `${MERGED_MARKER}\nMerged \`${defaultBranch}\` into this branch (${result.head.slice(0, 9)}) because its only conflicts were in JSON registries: ${result.files.map((file) => `\`${file}\``).join(", ")}. Pull before your next push: \`git pull --no-rebase\`.`,
            }).catch((error) => {
              if (!isLockedError(error)) throw error;
            }),
          );
        }
      }
    } finally {
      fs.rmSync(root, { recursive: true, force: true });
    }
  } else if (candidates.length) {
    core.info(`JSON merge candidates waiting for the ardia-agents App: ${candidates.map((candidate) => `#${candidate.number}`).join(", ")}`);
  }

  const entries = [];
  let newFlags = 0;
  let ensuredStalledLabel = false;
  for (const pr of prs) {
    const verdict = verdicts.get(pr.number);
    const jsonAttempt = tried[pr.number] && tried[pr.number].key === `${pr.head}:${mainSha}` ? tried[pr.number] : null;
    const reasons = stalledReasons(pr, verdict, defaultBranch, jsonAttempt, { team, autoMergeAllowed });
    const previous = stalledState[pr.number];
    let plan = stalledPlan(pr, reasons, previous, now);
    if (plan.action === "flag" && !pr.labels.includes(STALLED) && !previous) {
      if (newFlags >= MAX_NEW_FLAGS) plan = { action: "none" };
      else newFlags += 1;
    }
    let flagged = pr.labels.includes(STALLED) || Boolean(previous);
    if (plan.action !== "none") {
      if (dryRun) {
        actions.push({ number: pr.number, action: plan.action === "flag" ? "stalled" : "unstalled" });
        flagged = plan.action === "flag";
      } else {
        if (plan.action === "flag" && !pr.labels.includes(STALLED) && !ensuredStalledLabel) {
          ensuredStalledLabel = true;
          await attempt("stalled label", () => ensureLabel(github, repo, STALLED_SPEC));
        }
        await attempt(`stalled #${pr.number}`, async () => {
          const next = await applyStalled(github, repo, pr, plan, previous, core);
          if (next) stalledState[pr.number] = next;
          else delete stalledState[pr.number];
          flagged = plan.action === "flag" ? Boolean(next) : false;
          if (plan.action === "clear" || next) {
            actions.push({ number: pr.number, action: plan.action === "flag" ? "stalled" : "unstalled" });
          }
        });
      }
    }
    entries.push(boardEntry(pr, verdict, reasons, flagged));
  }

  const kept = await keepCaches(github, repo, defaultBranch, core, dryRun, now, clock, state);
  actions.push(...kept.actions);

  const wakeAction = await wakeLand(github, repo, defaultBranch, pickLandWakeTarget(prs, byHead, unseenSiblings, rawVerdicts, rerunNumbers), core, dryRun, now);
  if (wakeAction) actions.push(wakeAction);

  const reads = Object.fromEntries(prs.filter((pr) => rememberable(pr, byHead.get(pr.head) || [], verdicts.get(pr.number))).map((pr) => [pr.number, `${pr.print}:${pr.readAt}`]));
  const open = new Set(prs.map((pr) => String(pr.number)));
  const activeVisual = new Set(
    [...prs, ...[...unseenSiblings.values()].flat()]
      .filter((pr) => pr.baseOid)
      .map((pr) => `${pr.number}:${pr.head}:${pr.baseOid}`),
  );
  for (const number of Object.keys(stalledState)) if (!open.has(number)) delete stalledState[number];
  for (const number of Object.keys(tried)) if (!open.has(number)) delete tried[number];
  for (const key of Object.keys(visualCache)) if (!activeVisual.has(key)) delete visualCache[key];
  for (const key of Object.keys(uiSurfaceCache)) if (!activeVisual.has(key)) delete uiSurfaceCache[key];
  const board = {
    version: BOARD_VERSION,
    generatedAt: new Date(now).toISOString(),
    defaultBranch,
    mainSha,
    autoMergeAllowed,
    prs: entries,
    actions,
    state: { stalled: stalledState, jsonTried: tried, visualByHead: visualCache, uiSurfaceByHead: uiSurfaceCache, examinedRuns: examined.slice(-EXAMINED_KEEP), ...kept.stamps, reads },
  };
  if (dryRun) core.info(JSON.stringify({ actions, prs: entries.length }, null, 1));
  else await writeBoard(github, repo, board, refSha);
  if (failures.length) throw new Error(`The shepherd finished with ${failures.length} failure(s): ${failures.join("; ")}`);
  return board;
}

module.exports = {
  STALLED,
  STALLED_MARKER,
  BOARD_BRANCH,
  BOARD_FILE,
  BOARD_VERSION,
  QUIET_MS,
  MAX_FLAKY_DAYS,
  MAX_NEW_FLAGS,
  SIBLING_BATCH,
  PAGE,
  REREAD_MS,
  REREADS_PER_RUN,
  BOARD_QUERY,
  STALLED_QUERY,
  LAND_WORKFLOW,
  LAND_RUN_STALE_MS,
  CONTEXT_CONCURRENCY,
  CACHES_WORKFLOW,
  CACHE_USAGE_ROUTE,
  CACHE_DISPATCH_BYTES,
  CACHE_URGENT_BYTES,
  CACHE_PRUNE_COOLDOWN_MS,
  cachePruneDue,
  WINDOWS_WORKFLOW,
  WINDOWS_APP_CACHE_MARKER,
  windowsAppCacheDue,
  keepWindowsAppCache,
  guardCacheUsage,
  gateStateMatches,
  pickLandWakeTarget,
  isFreshActiveRun,
  wakeLand,
  isLockedError,
  applyStalled,
  mapConcurrent,
  describe,
  headerPrint,
  parseTeam,
  stalledReasons,
  stalledPlan,
  reasonsKey,
  validateFlaky,
  matchFlake,
  failedRuns,
  jsonCandidates,
  retargets,
  mergedBasesQuery,
  landedBases,
  boardEntry,
  readState,
  readPrs,
  writeBoard,
  run,
};
