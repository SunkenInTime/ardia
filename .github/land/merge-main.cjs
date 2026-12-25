const fs = require("node:fs");
const path = require("node:path");
const { spawnSync } = require("node:child_process");
const { MERGED_FILES } = require("./json-merge.cjs");

const DRIVER = path.join(__dirname, "json-merge.cjs");
const AUTHOR = { name: "Ardia PR shepherd", email: "41898282+github-actions[bot]@users.noreply.github.com" };
const BRANCH_PATTERN = /^[A-Za-z0-9._\/-]+$/;
const NETWORK_COMMANDS = new Set(["fetch", "push"]);
const FINAL_SKIPS = ["conflicts outside the JSON registries"];
const MISSING_REMOTE_REF = /couldn't find remote ref|remote ref does not exist|not found in upstream/i;
const FETCH_TIMEOUT_MS = 60_000;
const FETCH_RETRIES = 3;
const RETRY_DELAY_MS = 1_000;

function defaultSleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function authEnv(token, remote) {
  if (!token || !/^https:\/\//.test(remote || "")) return {};
  const basic = Buffer.from(`x-access-token:${token}`).toString("base64");
  return { GIT_CONFIG_COUNT: "1", GIT_CONFIG_KEY_0: `http.${remote}.extraheader`, GIT_CONFIG_VALUE_0: `AUTHORIZATION: basic ${basic}` };
}

function gitRunner(cwd, token, remote, timeoutMs = FETCH_TIMEOUT_MS) {
  const base = { ...process.env, GIT_TERMINAL_PROMPT: "0", GIT_AUTHOR_NAME: AUTHOR.name, GIT_AUTHOR_EMAIL: AUTHOR.email, GIT_COMMITTER_NAME: AUTHOR.name, GIT_COMMITTER_EMAIL: AUTHOR.email };
  delete base.LAND_APP_TOKEN;
  delete base.LAND_APP_PRIVATE_KEY;
  const networked = { ...base, ...authEnv(token, remote) };
  return (...args) => {
    const isNet = NETWORK_COMMANDS.has(args[0]);
    const env = isNet ? networked : base;
    const opts = { cwd, env, encoding: "utf8", maxBuffer: 1 << 26 };
    if (isNet && timeoutMs > 0) opts.timeout = timeoutMs;
    const result = spawnSync("git", args, opts);
    const stderr = result.stderr || (result.error ? result.error.message : "");
    return { status: result.status, stdout: result.stdout || "", stderr };
  };
}

function must(git, ...args) {
  const result = git(...args);
  if (result.status !== 0) throw new Error(`git ${args[0]} failed: ${result.stderr.trim().slice(0, 300)}`);
  return result.stdout;
}

function isMissingRemoteRef(result) {
  return Boolean(result && result.status !== 0 && MISSING_REMOTE_REF.test(result.stderr || ""));
}

async function fetchWithRetry(git, args, { retries = FETCH_RETRIES, retryDelayMs = RETRY_DELAY_MS, sleep = defaultSleep } = {}) {
  let result;
  for (let attempt = 1; attempt <= retries; attempt += 1) {
    result = git("fetch", ...args);
    if (result.status === 0 || isMissingRemoteRef(result)) return result;
    if (attempt < retries && retryDelayMs > 0) await sleep(retryDelayMs * attempt);
  }
  return result;
}

function conflictedFiles(mergeTreeOutput) {
  return mergeTreeOutput.split("\n").slice(1).map((line) => line.trim()).filter(Boolean);
}

function mergeMessage(defaultBranch, files) {
  return `Merge ${defaultBranch}: the PR shepherd merged the JSON registries both sides added to\n\n${files.map((file) => `- ${file}`).join("\n")}`;
}

function isFinal(result) {
  return result.outcome === "refused" || (result.outcome === "skipped" && FINAL_SKIPS.some((prefix) => (result.detail || "").startsWith(prefix)));
}

function validateTarget(branch, expectedHead) {
  if (!BRANCH_PATTERN.test(branch) || branch.startsWith("-") || branch.includes("..")) return { outcome: "skipped", detail: "branch name isn't one the shepherd handles" };
  if (!/^[0-9a-f]{40}$/.test(expectedHead)) return { outcome: "skipped", detail: "head isn't a commit id" };
  return null;
}

async function mergeFetched({ git, repoDir, workdir, bare, remote, token, branch, expectedHead, defaultBranch, mainSha, files, driver, confirm, dryRun, timeoutMs, retries, retryDelayMs, sleep }) {
  const fetched = await fetchWithRetry(git, ["-q", "--no-tags", "--filter=blob:none", "origin", `+refs/heads/${branch}:refs/remotes/origin/pr`], { retries, retryDelayMs, sleep });
  if (isMissingRemoteRef(fetched)) return { outcome: "skipped", mainSha, detail: "the branch no longer exists on the remote" };
  if (fetched.status !== 0) throw new Error(`git fetch failed: ${fetched.stderr.trim().slice(0, 300)}`);
  const head = must(git, "rev-parse", "refs/remotes/origin/pr").trim();
  if (head !== expectedHead) return { outcome: "skipped", mainSha, detail: "the branch moved since the shepherd read it" };
  const tree = git("merge-tree", "--write-tree", "--name-only", "--no-messages", "refs/remotes/origin/pr", `refs/remotes/origin/${defaultBranch}`);
  if (tree.status === 0) return { outcome: "skipped", mainSha, detail: `merges cleanly with ${defaultBranch} now` };
  if (tree.status !== 1) throw new Error(`git merge-tree failed: ${tree.stderr.trim().slice(0, 300)}`);
  const conflicted = conflictedFiles(tree.stdout);
  const others = conflicted.filter((file) => !files.includes(file));
  if (!conflicted.length || others.length) return { outcome: "skipped", mainSha, detail: `conflicts outside the JSON registries: ${others.join(", ") || "unknown"}` };
  const infoDir = bare ? path.join(repoDir, "info") : path.join(workdir, ".git", "info");
  const attributesPath = path.join(infoDir, "attributes");
  let workGit = git;
  if (bare) {
    must(git, "worktree", "add", "-q", "--detach", workdir, "refs/remotes/origin/pr");
    workGit = gitRunner(workdir, token, remote, timeoutMs);
  } else {
    must(git, "checkout", "-q", "--detach", "refs/remotes/origin/pr");
  }
  try {
    fs.mkdirSync(infoDir, { recursive: true });
    fs.writeFileSync(attributesPath, files.map((file) => `/${file} merge=ardia-json`).join("\n") + "\n");
    const merged = workGit(
      "-c",
      "merge.ardia-json.name=JSON three-way merge",
      "-c",
      `merge.ardia-json.driver=node ${JSON.stringify(driver)} %O %A %B %P`,
      "merge",
      "--no-ff",
      "-m",
      mergeMessage(defaultBranch, conflicted),
      `refs/remotes/origin/${defaultBranch}`,
    );
    if (merged.status !== 0) {
      workGit("merge", "--abort");
      const refusals = merged.stderr.match(/json-merge [^\n]+/g);
      if (!refusals) return { outcome: "error", mainSha, files: conflicted, detail: `git merge failed: ${merged.stderr.trim().slice(0, 300)}` };
      return { outcome: "refused", mainSha, files: conflicted, detail: refusals.join("; ").slice(0, 500) };
    }
    for (const file of conflicted) JSON.parse(fs.readFileSync(path.join(workdir, file), "utf8"));
    const commit = must(workGit, "rev-parse", "HEAD").trim();
    if (dryRun) return { outcome: "would-merge", mainSha, files: conflicted, head: commit };
    if (!(await confirm())) return { outcome: "skipped", mainSha, detail: "the PR changed while it was being merged" };
    const pushed = workGit("push", "-q", `--force-with-lease=refs/heads/${branch}:${expectedHead}`, "origin", `HEAD:refs/heads/${branch}`);
    if (pushed.status !== 0) return { outcome: "skipped", mainSha, detail: `push refused: ${pushed.stderr.trim().slice(0, 200)}` };
    return { outcome: "merged", mainSha, files: conflicted, head: commit };
  } finally {
    fs.rmSync(attributesPath, { force: true });
    if (bare) {
      git("worktree", "remove", "--force", workdir);
      fs.rmSync(workdir, { recursive: true, force: true });
      git("worktree", "prune");
    }
  }
}

async function mergeMain({ remote, token, branch, expectedHead, defaultBranch = "main", workdir, files = MERGED_FILES, driver = DRIVER, confirm = async () => true, dryRun = false, timeoutMs = FETCH_TIMEOUT_MS, retries = FETCH_RETRIES, retryDelayMs = RETRY_DELAY_MS, sleep = defaultSleep }) {
  const invalid = validateTarget(branch, expectedHead);
  if (invalid) return invalid;
  fs.mkdirSync(workdir, { recursive: true });
  const git = gitRunner(workdir, token, remote, timeoutMs);
  must(git, "init", "-q");
  must(git, "remote", "add", "origin", remote);
  const fetchedMain = await fetchWithRetry(git, ["-q", "--no-tags", "--filter=blob:none", "origin", `+refs/heads/${defaultBranch}:refs/remotes/origin/${defaultBranch}`], { retries, retryDelayMs, sleep });
  if (fetchedMain.status !== 0) throw new Error(`git fetch failed: ${fetchedMain.stderr.trim().slice(0, 300)}`);
  const mainSha = must(git, "rev-parse", `refs/remotes/origin/${defaultBranch}`).trim();
  return mergeFetched({ git, repoDir: workdir, workdir, bare: false, remote, token, branch, expectedHead, defaultBranch, mainSha, files, driver, confirm, dryRun, timeoutMs, retries, retryDelayMs, sleep });
}

async function mergeCandidates({ candidates, remote, token, defaultBranch = "main", root, files = MERGED_FILES, driver = DRIVER, confirm = async () => true, dryRun = false, timeoutMs = FETCH_TIMEOUT_MS, retries = FETCH_RETRIES, retryDelayMs = RETRY_DELAY_MS, sleep = defaultSleep }) {
  if (!candidates.length) return [];
  fs.mkdirSync(root, { recursive: true });
  const repoDir = path.join(root, "repo.git");
  const results = [];
  try {
    fs.mkdirSync(repoDir, { recursive: true });
    const git = gitRunner(repoDir, token, remote, timeoutMs);
    must(git, "init", "-q", "--bare");
    must(git, "remote", "add", "origin", remote);
    const fetchedMain = await fetchWithRetry(git, ["-q", "--no-tags", "--filter=blob:none", "origin", `+refs/heads/${defaultBranch}:refs/remotes/origin/${defaultBranch}`], { retries, retryDelayMs, sleep });
    if (fetchedMain.status !== 0) throw new Error(`git fetch failed: ${fetchedMain.stderr.trim().slice(0, 300)}`);
    const mainSha = must(git, "rev-parse", `refs/remotes/origin/${defaultBranch}`).trim();
    for (const candidate of candidates) {
      const invalid = validateTarget(candidate.branch, candidate.head);
      if (invalid) {
        results.push({ number: candidate.number, head: candidate.head, ...invalid });
        continue;
      }
      const workdir = path.join(root, String(candidate.number));
      try {
        git("update-ref", "-d", "refs/remotes/origin/pr");
        const result = await mergeFetched({
          git,
          repoDir,
          workdir,
          bare: true,
          remote,
          token,
          branch: candidate.branch,
          expectedHead: candidate.head,
          defaultBranch,
          mainSha,
          files,
          driver: typeof driver === "function" ? driver(candidate) : driver,
          confirm: () => confirm(candidate),
          dryRun,
          timeoutMs,
          retries,
          retryDelayMs,
          sleep,
        });
        results.push({ number: candidate.number, head: candidate.head, ...result });
      } catch (error) {
        results.push({ number: candidate.number, head: candidate.head, outcome: "error", detail: error.message.slice(0, 300) });
      } finally {
        fs.rmSync(workdir, { recursive: true, force: true });
        git("update-ref", "-d", "refs/remotes/origin/pr");
      }
    }
  } catch (error) {
    for (const candidate of candidates) {
      if (results.some((item) => item.number === candidate.number)) continue;
      results.push({ number: candidate.number, head: candidate.head, outcome: "error", detail: error.message.slice(0, 300) });
    }
  } finally {
    fs.rmSync(repoDir, { recursive: true, force: true });
  }
  return results;
}

module.exports = { mergeMain, mergeCandidates, conflictedFiles, authEnv, isFinal, isMissingRemoteRef };
