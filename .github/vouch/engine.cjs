const fs = require("fs");
const path = require("path");

const APPROVAL_CONTEXT = "engine-ci/approved";
const ENGINE_WORKFLOW = "engine.yml";
const MAINTAINER_PERMISSIONS = ["admin", "write"];
const ENGINE_PLATFORMS = ["linux-x64", "win-x64", "mac-arm64"];
const ROOT = path.resolve(__dirname, "..", "..");

function parseList(text) {
  const entries = new Map();
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    if (!line || line.startsWith("#")) continue;
    const denounced = line.startsWith("-");
    const rest = denounced ? line.slice(1) : line;
    const space = rest.indexOf(" ");
    const handle = (space === -1 ? rest : rest.slice(0, space)).toLowerCase();
    const colon = handle.indexOf(":");
    const platform = colon === -1 ? null : handle.slice(0, colon);
    const login = colon === -1 ? handle : handle.slice(colon + 1);
    if (!login || (platform && platform !== "github")) continue;
    const seen = entries.get(login);
    entries.set(login, { denounced: denounced || Boolean(seen && seen.denounced) });
  }
  return entries;
}

function engineStatus({ vouched, team, login, permission }) {
  if (!login || login.endsWith("[bot]")) return "unknown";
  const key = login.toLowerCase();
  const listed = vouched.get(key);
  const teamEntry = team.get(key);
  if ((listed && listed.denounced) || (teamEntry && teamEntry.denounced)) return "denounced";
  if (teamEntry) return "team";
  if (MAINTAINER_PERMISSIONS.includes(permission)) return "collaborator";
  if (listed) return "vouched";
  return "unknown";
}

function engineAllowed({ status, approvedHead }) {
  if (status === "denounced") return { run: false, reason: "The author is denounced." };
  if (["team", "collaborator", "vouched"].includes(status)) return { run: true, reason: `The author is trusted (${status}).` };
  if (approvedHead) return { run: true, reason: "A maintainer approved this exact head with /engine." };
  return { run: false, reason: "Engine builds run for vouched authors and maintainers. A maintainer approves one head with `/engine`." };
}

function session({ github, context, core }) {
  const read = (rel) => fs.readFileSync(path.join(ROOT, rel), "utf8");
  return {
    github,
    context,
    core,
    repo: context.repo,
    defaultBranch: (context.payload && context.payload.repository && context.payload.repository.default_branch) || "main",
    vouched: parseList(read(".github/VOUCHED.td")),
    team: parseList(read(".github/TEAM.td")),
  };
}

async function permissionOf(s, login) {
  try {
    const { data } = await s.github.rest.repos.getCollaboratorPermissionLevel({ ...s.repo, username: login });
    return data.permission;
  } catch (error) {
    if (error.status === 404) return "none";
    throw error;
  }
}

async function statusFor(s, login) {
  return engineStatus({ vouched: s.vouched, team: s.team, login, permission: await permissionOf(s, login) });
}

async function headApproved(s, sha) {
  const statuses = await s.github.paginate(s.github.rest.repos.listCommitStatusesForRef, { ...s.repo, ref: sha, per_page: 100 });
  for (const st of statuses) {
    if (st.context !== APPROVAL_CONTEXT || st.state !== "success") continue;
    if (!st.creator || st.creator.login !== "github-actions[bot]") continue;
    const approver = (st.description || "").replace(/^approved by @/, "");
    if (MAINTAINER_PERMISSIONS.includes(await permissionOf(s, approver))) return true;
  }
  return false;
}

async function decide(s, pr) {
  const status = await statusFor(s, pr.user && pr.user.login);
  const approvedHead = status === "denounced" ? false : await headApproved(s, pr.head.sha);
  return engineAllowed({ status, approvedHead });
}

async function engineGate(args) {
  const s = session(args);
  const number = s.context.payload.pull_request.number;
  const { data: pr } = await s.github.rest.pulls.get({ ...s.repo, pull_number: number });
  let decision;
  if (!pr.base || pr.base.ref !== s.defaultBranch) decision = { run: false, reason: `Engine builds run for pull requests into ${s.defaultBranch} only.` };
  else if (pr.head.sha !== s.context.payload.pull_request.head.sha) decision = { run: false, reason: "The pull request moved on; its newer head has its own run." };
  else decision = await decide(s, pr);
  s.core.setOutput("run", decision.run ? "true" : "false");
  s.core.info(decision.reason);
  if (!decision.run) await s.core.summary.addRaw(`## Engine build skipped\n\n${decision.reason}\n`).write();
}

async function pullForRun(s, run) {
  const owner = run.head_repository && run.head_repository.owner && run.head_repository.owner.login;
  if (!owner || !run.head_branch) return { error: "The run names no head repository or branch." };
  const { data: pulls } = await s.github.rest.pulls.list({ ...s.repo, state: "open", head: `${owner}:${run.head_branch}`, per_page: 10 });
  const matches = pulls.filter(
    (p) => p.head.sha === run.head_sha && p.head.repo && p.head.repo.id === run.head_repository.id && p.base && p.base.ref === s.defaultBranch,
  );
  if (matches.length !== 1) return { error: `Expected one open pull request at ${run.head_sha}, found ${matches.length}.` };
  return { pr: matches[0] };
}

async function engineStoreTarget(args) {
  const s = session(args);
  const run = s.context.payload.workflow_run;
  const no = (reason) => {
    s.core.setOutput("store", "false");
    s.core.info(reason);
  };
  if (run.event !== "pull_request") return no("Not a pull request run.");
  const found = await pullForRun(s, run);
  if (found.error) return no(found.error);
  const { data: pr } = await s.github.rest.pulls.get({ ...s.repo, pull_number: found.pr.number });
  if (pr.head.sha !== run.head_sha) return no("The pull request moved on since this run.");
  const decision = await decide(s, pr);
  if (!decision.run) return no(decision.reason);
  s.core.setOutput("store", "true");
  s.core.setOutput("pr", String(pr.number));
  s.core.setOutput("attempt", `${run.id}-${run.run_attempt}`);
}

async function newestGatedRun(s, runs) {
  for (const run of [...runs].sort((a, b) => b.id - a.id)) {
    const { data } = await s.github.rest.actions.listJobsForWorkflowRun({ ...s.repo, run_id: run.id, filter: "latest", per_page: 100 });
    const gate = (data.jobs || []).find((job) => job.name === "gate");
    if (gate && gate.conclusion !== "skipped") return run;
  }
  return null;
}

async function engineCommand(args) {
  const s = session(args);
  const { context, github, repo, core } = s;
  const commenter = context.payload.comment.user.login;
  const react = (content) => github.rest.reactions.createForIssueComment({ ...repo, comment_id: context.payload.comment.id, content });
  if (!MAINTAINER_PERMISSIONS.includes(await permissionOf(s, commenter))) {
    await react("-1");
    return core.info(`@${commenter} lacks write access; /engine needs it.`);
  }
  const { data: pr } = await github.rest.pulls.get({ ...repo, pull_number: context.payload.issue.number });
  if (pr.state !== "open" || !pr.base || pr.base.ref !== s.defaultBranch) return react("confused");
  if ((await statusFor(s, pr.user.login)) === "denounced") return react("-1");
  await github.rest.repos.createCommitStatus({
    ...repo,
    sha: pr.head.sha,
    state: "success",
    context: APPROVAL_CONTEXT,
    description: `approved by @${commenter}`,
  });
  const runs = await github.paginate(github.rest.actions.listWorkflowRuns, {
    ...repo,
    workflow_id: ENGINE_WORKFLOW,
    event: "pull_request",
    head_sha: pr.head.sha,
    per_page: 20,
  });
  const mine = runs.filter(
    (r) =>
      r.head_repository &&
      r.head_repository.id === pr.head.repo.id &&
      r.head_branch === pr.head.ref &&
      (!r.pull_requests || !r.pull_requests.length || r.pull_requests.some((p) => p.number === pr.number)),
  );
  if (!mine.length) {
    await react("confused");
    return core.info("No Engine CI run for this head: it changes nothing an engine is built from.");
  }
  const run = await newestGatedRun(s, mine);
  if (!run) {
    await react("confused");
    return core.info("Every Engine CI run for this head skipped its gate (a title or body edit, or Engine CI isn't switched on), so none can build.");
  }
  if (run.status !== "completed") {
    await github.rest.actions.cancelWorkflowRun({ ...repo, run_id: run.id });
    for (let i = 0; i < 12; i += 1) {
      await new Promise((r) => setTimeout(r, 10000));
      const { data } = await github.rest.actions.getWorkflowRun({ ...repo, run_id: run.id });
      if (data.status === "completed") break;
    }
  }
  await github.rest.actions.reRunWorkflow({ ...repo, run_id: run.id });
  await react("rocket");
}

async function engineStoredComment(args) {
  const s = session(args);
  const number = Number(process.env.PR);
  const stored = JSON.parse(fs.readFileSync(process.env.STORED, "utf8")).filter((x) => ENGINE_PLATFORMS.includes(x.platform));
  if (!stored.length) return;
  const lines = stored.map((x) => `- \`${x.platform}\`: \`engine/scripts/fetch-ci-engine.sh --pr ${number} --platform ${x.platform}\``);
  const marker = "<!-- engine-ci-stored -->";
  const body = `${marker}\nEngines for ${stored[0].head.slice(0, 12)}, for vouched contributors and maintainers:\n\n${lines.join("\n")}\n`;
  const comments = await s.github.paginate(s.github.rest.issues.listComments, { ...s.repo, issue_number: number, per_page: 100 });
  const mine = comments.find((c) => c.user && c.user.login === "github-actions[bot]" && c.body.startsWith(marker));
  if (mine) await s.github.rest.issues.updateComment({ ...s.repo, comment_id: mine.id, body });
  else await s.github.rest.issues.createComment({ ...s.repo, issue_number: number, body });
}

function engineAccessPlan({ vouched, team, maintainers, members, outside, pending, roles = {}, invited = {} }) {
  const lower = (xs) => new Set([...xs].map((x) => x.toLowerCase()));
  const denounced = new Set([...vouched, ...team].filter(([, e]) => e.denounced).map(([login]) => login));
  const memberSet = lower(members);
  const outsideSet = lower(outside);
  const pendingSet = lower(pending);
  const wanted = new Set();
  for (const [login, entry] of [...team, ...vouched]) if (!entry.denounced) wanted.add(login);
  if (maintainers) for (const login of lower(maintainers)) wanted.add(login);
  else for (const login of [...outsideSet, ...pendingSet]) wanted.add(login);
  for (const login of denounced) wanted.delete(login);
  for (const login of [...wanted]) if (login.endsWith("[bot]") || memberSet.has(login)) wanted.delete(login);
  const role = Object.fromEntries(Object.entries(roles).map(([k, v]) => [k.toLowerCase(), v]));
  const invitedAs = Object.fromEntries(Object.entries(invited).map(([k, v]) => [k.toLowerCase(), v]));
  return {
    add: [...wanted].filter((l) => !outsideSet.has(l) && !pendingSet.has(l)).sort(),
    remove: [...outsideSet].filter((l) => !wanted.has(l)).sort(),
    cancel: [...pendingSet].filter((l) => !wanted.has(l)).sort(),
    downgrade: [...outsideSet].filter((l) => wanted.has(l) && role[l] && !["read", "pull"].includes(role[l])).sort(),
    downgradeInvites: [...pendingSet].filter((l) => wanted.has(l) && invitedAs[l] && !["read", "pull"].includes(invitedAs[l])).sort(),
    keep: [...wanted].sort(),
    denounced: [...denounced].sort(),
  };
}

function seatBudget({ outside, pending, plan, limit, removed = plan.remove, withdrawn = plan.cancel }) {
  const held = outside.length - removed.length + pending.length - withdrawn.length;
  const room = limit ? Math.max(0, limit - held) : plan.add.length;
  return { held, invite: plan.add.slice(0, room), skipped: plan.add.slice(room) };
}

async function engineAccessSync({ github, context, core, getOctokit }) {
  const s = session({ github, context, core });
  const [owner, name] = (process.env.ENGINES_REPO || "").split("/");
  if (!owner || !name) throw new Error("ENGINES_REPO must be owner/name");
  const engines = getOctokit(process.env.ENGINES_TOKEN);
  const dryRun = process.env.DRY_RUN === "true";
  let maintainers = null;
  try {
    const collaborators = await github.paginate(github.rest.repos.listCollaborators, { ...s.repo, affiliation: "all", per_page: 100 });
    maintainers = collaborators.filter((c) => c.permissions && (c.permissions.admin || c.permissions.push)).map((c) => c.login);
  } catch (error) {
    core.warning(`couldn't list ${s.repo.owner}/${s.repo.repo}'s collaborators (${error.status || error.message}): this run only revokes and adds from TEAM.td and VOUCHED.td, and keeps everyone else's current access`);
  }
  const members = (await engines.paginate(engines.rest.orgs.listMembers, { org: owner, per_page: 100 })).map((m) => m.login);
  const collaborators = await engines.paginate(engines.rest.repos.listCollaborators, { owner, repo: name, affiliation: "outside", per_page: 100 });
  const outside = collaborators.map((c) => c.login);
  const roles = Object.fromEntries(collaborators.map((c) => [c.login, c.role_name || (c.permissions && c.permissions.push ? "write" : "read")]));
  const invitations = await engines.paginate(engines.rest.repos.listInvitations, { owner, repo: name, per_page: 100 });
  const pending = invitations.map((i) => i.invitee && i.invitee.login).filter(Boolean);
  const invited = Object.fromEntries(invitations.filter((i) => i.invitee).map((i) => [i.invitee.login, i.permissions]));
  const plan = engineAccessPlan({ vouched: s.vouched, team: s.team, maintainers, members, outside, pending, roles, invited });
  const budget = seatBudget({ outside, pending, plan, limit: Number(process.env.MAX_OUTSIDE_COLLABORATORS || 0) });
  const lines = [
    `## Engine access${dryRun ? " (dry run)" : ""}`,
    "",
    `Read access to ${owner}/${name} for ${plan.keep.length} people. Each outside collaborator and pending invitation uses a paid seat: ${budget.held + budget.invite.length} after this run.`,
    "",
    `- Remove: ${plan.remove.join(", ") || "nobody"}`,
    `- Withdraw invitations: ${plan.cancel.join(", ") || "none"}`,
    `- Cut to read: ${[...plan.downgrade, ...plan.downgradeInvites.map((l) => `${l} (invitation)`)].join(", ") || "nobody"}`,
    `- Invite: ${budget.invite.join(", ") || "nobody"}`,
    `- Not invited, over MAX_OUTSIDE_COLLABORATORS: ${budget.skipped.join(", ") || "nobody"}`,
  ];
  await core.summary.addRaw(lines.join("\n") + "\n").write();
  if (dryRun) return { plan, budget };
  const failures = [];
  const attempt = async (what, call) => {
    try {
      await call();
      return true;
    } catch (error) {
      failures.push(`${what}: ${error.status || error.message}`);
      return false;
    }
  };
  const removed = [];
  for (const login of plan.remove) {
    if (await attempt(`remove ${login}`, () => engines.rest.repos.removeCollaborator({ owner, repo: name, username: login }))) removed.push(login);
  }
  const withdrawn = [];
  for (const invitation of invitations) {
    const login = invitation.invitee && invitation.invitee.login.toLowerCase();
    if (login && plan.cancel.includes(login)) {
      if (await attempt(`withdraw ${login}`, () => engines.rest.repos.deleteInvitation({ owner, repo: name, invitation_id: invitation.id }))) withdrawn.push(login);
    }
    if (login && plan.downgradeInvites.includes(login)) {
      await attempt(`cut ${login}'s invitation to read`, () => engines.rest.repos.updateInvitation({ owner, repo: name, invitation_id: invitation.id, permissions: "read" }));
    }
  }
  for (const login of plan.downgrade) await attempt(`cut ${login} to read`, () => engines.rest.repos.addCollaborator({ owner, repo: name, username: login, permission: "pull" }));
  const confirmed = seatBudget({ outside, pending, plan, limit: Number(process.env.MAX_OUTSIDE_COLLABORATORS || 0), removed, withdrawn });
  for (const login of confirmed.invite) await attempt(`invite ${login}`, () => engines.rest.repos.addCollaborator({ owner, repo: name, username: login, permission: "pull" }));
  if (plan.downgradeInvites.length) {
    const accepted = await engines.paginate(engines.rest.repos.listCollaborators, { owner, repo: name, affiliation: "outside", per_page: 100 });
    for (const c of accepted) {
      if (plan.downgradeInvites.includes(c.login.toLowerCase()) && !["read", "pull"].includes(c.role_name)) {
        await attempt(`cut ${c.login} to read`, () => engines.rest.repos.addCollaborator({ owner, repo: name, username: c.login, permission: "pull" }));
      }
    }
  }
  if (failures.length) throw new Error(`engine access: ${failures.length} changes failed: ${failures.join("; ")}`);
  if (confirmed.skipped.length) core.warning(`${confirmed.skipped.length} people weren't invited: MAX_OUTSIDE_COLLABORATORS is full`);
  return { plan, budget: confirmed };
}

async function enginePrune({ github, context, core, getOctokit }) {
  const s = session({ github, context, core });
  const [owner, name] = (process.env.ENGINES_REPO || "").split("/");
  const engines = getOctokit(process.env.ENGINES_TOKEN);
  const keepDays = Number(process.env.KEEP_DAYS || 14);
  const releases = await engines.paginate(engines.rest.repos.listReleases, { owner, repo: name, per_page: 100 });
  const pruned = [];
  const closedLongAgo = (pr) => pr.state === "closed" && Date.now() - Date.parse(pr.closed_at) >= keepDays * 86400000;
  for (const release of releases) {
    const m = /^pr-([1-9][0-9]*)$/.exec(release.tag_name);
    if (!m) continue;
    const { data: first } = await github.rest.pulls.get({ ...s.repo, pull_number: Number(m[1]) });
    if (!closedLongAgo(first)) continue;
    const assets = await engines.paginate(engines.rest.repos.listReleaseAssets, { owner, repo: name, release_id: release.id, per_page: 100 });
    if (assets.some((a) => Date.parse(a.created_at) > Date.parse(first.closed_at))) continue;
    const { data: again } = await github.rest.pulls.get({ ...s.repo, pull_number: Number(m[1]) });
    if (!closedLongAgo(again) || again.closed_at !== first.closed_at) continue;
    await engines.rest.repos.deleteRelease({ owner, repo: name, release_id: release.id });
    await engines.rest.git.deleteRef({ owner, repo: name, ref: `tags/${release.tag_name}` }).catch(() => {});
    pruned.push(release.tag_name);
  }
  core.info(`pruned ${pruned.length} releases: ${pruned.join(", ")}`);
  return pruned;
}

module.exports = {
  parseList,
  engineStatus,
  engineAllowed,
  engineGate,
  engineStoreTarget,
  engineCommand,
  engineStoredComment,
  engineAccessPlan,
  seatBudget,
  engineAccessSync,
  enginePrune,
  APPROVAL_CONTEXT,
  ENGINE_PLATFORMS,
};
