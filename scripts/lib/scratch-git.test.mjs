import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { SCRATCH_GIT_CONFIG } from "./scratch-git.mjs";

const repo = fileURLToPath(new URL("../..", import.meta.url));
const HELPER = "scratch-git.mjs";
const UPKEEP = new Set(["maintenance", "gc"]);
const DETACHES = /"category":"maintenance","label":"detach"/;
const WRITES_A_REPOSITORY = /["'`](?:init|commit|push|fetch|merge|rebase|am|pull|cherry-pick)["'`]|\bgit (?:-C \S+ )?(?:init|commit|push|fetch|merge|rebase|pull)\b/;

function upkeepStarts(t, config) {
  const root = mkdtempSync(join(tmpdir(), "scratch-git-test-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const trace = join(root, "trace");
  const env = { ...process.env, GIT_CONFIG_GLOBAL: config, GIT_CONFIG_NOSYSTEM: "1", GIT_TRACE2_EVENT: trace };
  const git = (...args) => execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@localhost", ...args], { cwd: root, env, stdio: "ignore" });
  git("init", "-q", "--bare", "origin.git");
  git("init", "-q", "work");
  git("-C", "work", "commit", "-q", "--allow-empty", "-m", "one");
  git("-C", "work", "push", "-q", join(root, "origin.git"), "HEAD:refs/heads/main");
  git("-C", "work", "fetch", "-q", join(root, "origin.git"), "main");
  const events = readFileSync(trace, "utf8");
  assert.ok(!DETACHES.test(events), "git detached its maintenance, which can still be writing the trace while this test reads it");
  const started = (event) => event.event === "start" && UPKEEP.has(event.argv[1]);
  return events.trim().split("\n").map((line) => JSON.parse(line)).filter(started).length;
}

test("git starts no upkeep in a scratch repository, nor in the one that receives a push", (t) => {
  assert.equal(process.env.GIT_CONFIG_GLOBAL, SCRATCH_GIT_CONFIG);
  assert.equal(upkeepStarts(t, SCRATCH_GIT_CONFIG), 0);
});

test("without the helper git does start it, so the check above can fail", (t) => {
  const plain = join(mkdtempSync(join(tmpdir(), "scratch-git-plain-")), "config");
  t.after(() => rmSync(join(plain, ".."), { recursive: true, force: true }));
  writeFileSync(plain, "[maintenance]\n\tautoDetach = false\n[gc]\n\tautoDetach = false\n");
  assert.ok(upkeepStarts(t, plain) >= 3);
});

function commitsMadeIn(t, command, args) {
  const root = mkdtempSync(join(tmpdir(), "scratch-git-other-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const [other, scratch] = ["other", "scratch"].map((name) => join(root, name));
  const names = { GIT_AUTHOR_NAME: "t", GIT_AUTHOR_EMAIL: "t@localhost", GIT_COMMITTER_NAME: "t", GIT_COMMITTER_EMAIL: "t@localhost" };
  execFileSync("git", ["init", "-q", other]);
  mkdirSync(scratch);
  const inherited = { ...process.env, ...names, GIT_DIR: join(other, ".git"), GIT_WORK_TREE: other, GIT_INDEX_FILE: join(other, ".git/index"), GIT_CONFIG_COUNT: "1", GIT_CONFIG_KEY_0: "core.abbrev", GIT_CONFIG_VALUE_0: "12" };
  const { status, stderr, stdout } = spawnSync(command, [...args, scratch], { cwd: repo, env: inherited, encoding: "utf8" });
  assert.equal(status, 0, stderr);
  assert.equal(stdout.trim(), "12", "settings from the environment still reach git");
  const commits = (directory) => (existsSync(join(directory, ".git")) ? execFileSync("git", ["-C", directory, "rev-list", "--all", "--count"], { encoding: "utf8" }).trim() : "none");
  return { other: commits(other), scratch: commits(scratch) };
}

const JS_COMMIT = 'const { execFileSync } = await import("node:child_process"); const cwd = process.argv[1]; for (const args of [["init", "-q"], ["commit", "-q", "--allow-empty", "-m", "one"]]) execFileSync("git", args, { cwd }); console.log(execFileSync("git", ["config", "core.abbrev"], { cwd, encoding: "utf8" }));';
const PYTHON_COMMIT = 'subprocess.check_call(["git", "init", "-q"], cwd=sys.argv[1]); subprocess.check_call(["git", "commit", "-q", "--allow-empty", "-m", "one"], cwd=sys.argv[1]); print(subprocess.check_output(["git", "config", "core.abbrev"], cwd=sys.argv[1], text=True))';

test("a test started inside a git hook writes to its scratch repository, not to the one the hook names", (t) => {
  const node = (helper) => commitsMadeIn(t, process.execPath, ["--input-type=module", "-e", `${helper}${JS_COMMIT}`]);
  assert.deepEqual(node('await import("./scripts/lib/scratch-git.mjs"); '), { other: "0", scratch: "1" });
  assert.deepEqual(node(""), { other: "1", scratch: "none" }, "without the helper the other repository is written to, so the check above can fail");
});

test("the helpers load on a machine without git, so a test can still skip itself", (t) => {
  const empty = mkdtempSync(join(tmpdir(), "scratch-git-none-"));
  t.after(() => rmSync(empty, { recursive: true, force: true }));
  const { status, stderr } = spawnSync(process.execPath, ["--input-type=module", "-e", 'await import("./scripts/lib/scratch-git.mjs");'], { cwd: repo, env: { ...process.env, PATH: empty }, encoding: "utf8" });
  assert.equal(status, 0, stderr);
  const python = spawnSync("python3", ["-c", "import sys; print(sys.executable)"], { encoding: "utf8" }).stdout?.trim();
  if (python) assert.equal(spawnSync(python, ["-B", "-c", "import sys; sys.path.insert(0, 'scripts/lib'); import scratch_git"], { cwd: repo, env: { ...process.env, PATH: empty } }).status, 0);
});

test("the Python helper keeps to the scratch repository, too", { skip: spawnSync("python3", ["--version"]).status !== 0 && "needs python3" }, (t) => {
  const program = `import subprocess, sys; sys.path.insert(0, "scripts/lib"); import scratch_git; ${PYTHON_COMMIT}`;
  assert.deepEqual(commitsMadeIn(t, "python3", ["-B", "-c", program]), { other: "0", scratch: "1" });
});

const SETS_ANOTHER_CONFIG = /GIT_CONFIG_GLOBAL["']?\s*(?::|=(?!=))(?!\s*SCRATCH_GIT_CONFIG\b)/;
const PYTHON_HELPER = /^(?:import scratch_git|from scratch_git import SCRATCH_GIT_CONFIG)\b/m;
const NO_UPKEEP = {
  "engine/patches/build/tests/test_linux_distro_packages.py": "runs no git",
  "engine/patches/build/tests/test_platform_tooling.py": "its git calls start no maintenance",
  "engine/windows/prebuilt_test.py": "commits with commit-tree, which starts no maintenance",
};
const OWN_CONFIG = {
  "tools/checks/conventions/conventions.test.mjs": "copies itself elsewhere, so it clears git's variables itself and passes maintenance.auto=false to its git calls",
  "scripts/dev/agent/git-upkeep.test.mjs": "tests git's maintenance itself, and passes maintenance.auto=false to its other git calls",
  "scripts/dev/agent/guard-git.test.mjs": "tests a global config file, in two calls that write to no repository",
  "scripts/lib/scratch-git.test.mjs": "measures git with and without the helper",
};

function withoutTheHelper(text) {
  const writes = /\bmkdtemp/.test(text) && /\bgit\b/.test(text) && WRITES_A_REPOSITORY.test(text);
  return writes && (!text.includes(HELPER) || SETS_ANOTHER_CONFIG.test(text));
}

test("the check sees a missing helper, and a config file that takes its place", () => {
  const body = 'const dir = mkdtempSync("x"); git("commit");';
  assert.ok(withoutTheHelper(body));
  assert.ok(!withoutTheHelper(`import "./${HELPER}"; ${body}`));
  assert.ok(withoutTheHelper(`import "./${HELPER}"; ${body} const env = { GIT_CONFIG_GLOBAL: join(dir, "gitconfig") };`));
  assert.ok(!withoutTheHelper(`import { SCRATCH_GIT_CONFIG } from "./${HELPER}"; ${body} const env = { GIT_CONFIG_GLOBAL: SCRATCH_GIT_CONFIG };`));
});

test("every test that writes to a git repository in a scratch folder uses the helper", () => {
  const files = execFileSync("git", ["-C", repo, "ls-files", "-z", "*.test.mjs", "*.test.cjs", "*.test.js", "*.test.ts"], { encoding: "utf8", maxBuffer: 1 << 26 }).split("\0").filter((file) => file && existsSync(join(repo, file)));
  const unusual = files.filter((file) => withoutTheHelper(readFileSync(join(repo, file), "utf8")));
  assert.deepEqual(Object.keys(OWN_CONFIG).filter((file) => !unusual.includes(file)), [], "an exception that is no longer needed");
  const missing = unusual.filter((file) => !(file in OWN_CONFIG));
  assert.deepEqual(missing, [], `import scripts/lib/${HELPER}, or git can write to another repository, or still write while the test deletes its folder`);
});

function pythonWithoutTheHelper(text) {
  const writes = /\b(?:mkdtemp|TemporaryDirectory)\b/.test(text) && /\bgit\b/.test(text) && WRITES_A_REPOSITORY.test(text);
  return writes && (!PYTHON_HELPER.test(text) || SETS_ANOTHER_CONFIG.test(text));
}

test("the Python helper gives git the same settings, and removes its folder", { skip: spawnSync("python3", ["--version"]).status !== 0 && "needs python3" }, () => {
  const show = "import os, sys; sys.path.insert(0, 'scripts/lib'); import scratch_git; assert os.environ['GIT_CONFIG_GLOBAL'] == scratch_git.SCRATCH_GIT_CONFIG; print(scratch_git.SCRATCH_GIT_CONFIG); print(open(scratch_git.SCRATCH_GIT_CONFIG).read(), end='')";
  const [file, ...settings] = execFileSync("python3", ["-B", "-c", show], { cwd: repo, encoding: "utf8" }).split("\n");
  assert.equal(settings.join("\n"), readFileSync(SCRATCH_GIT_CONFIG, "utf8"));
  assert.ok(!existsSync(dirname(file)));
});

test("every Python test that writes to a git repository in a scratch folder uses the helper", () => {
  const body = 'tempfile.mkdtemp()\nrun(["git", "commit"], env={"GIT_CONFIG_GLOBAL": os.devnull})\n';
  assert.ok(pythonWithoutTheHelper(body));
  assert.ok(pythonWithoutTheHelper(`import scratch_git\n${body}`));
  assert.ok(!pythonWithoutTheHelper(`from scratch_git import SCRATCH_GIT_CONFIG\n${body.replace("os.devnull", "SCRATCH_GIT_CONFIG")}`));
  const files = execFileSync("git", ["-C", repo, "ls-files", "-z", "*test*.py"], { encoding: "utf8", maxBuffer: 1 << 26 }).split("\0").filter((file) => file && existsSync(join(repo, file)));
  const unusual = files.filter((file) => pythonWithoutTheHelper(readFileSync(join(repo, file), "utf8")));
  assert.deepEqual(unusual, Object.keys(NO_UPKEEP).sort(), "import scripts/lib/scratch_git.py, or say here why git never starts its maintenance");
});

const APPLE_SDK_VARS = ["SDKROOT", "DEVELOPER_DIR"];

function setsAppleSdkVar(text, name) {
  return new RegExp(
    String.raw`(?:(?:\b|["'])${name}["']?\s*:(?![-=+?])|\.${name}\s*=(?!=)|\[["']${name}["']\]\s*=(?!=))(?!\s*undefined\b)`,
  ).test(text);
}

function sanitizesTool(text, tool, name) {
  const inlineEnv = new RegExp(String.raw`\benv\b[^\n;]*-u\s+${name}\b[^\n;]*\b${tool}\b`);
  const wrappedTool = new RegExp(
    String.raw`(?:tool\([^)]*["']${tool}["']|join\([^)]*["']${tool}["']\))[\s\S]{0,400}?(?:\bunset\b[^\n;]*\b${name}\b|\benv\b[^\n;]*-u\s+${name}\b)`,
  );
  return inlineEnv.test(text) || wrappedTool.test(text);
}

function unguardedAppleSdkEnv(text) {
  const blocks = text.split(/(?=^test\s*\()/m);
  for (const name of APPLE_SDK_VARS) {
    const settingBlocks = blocks.filter((block) => setsAppleSdkVar(block, name));
    if (settingBlocks.length === 0) continue;
    const guardsGit = sanitizesTool(text, "git", name);
    const guardsPython = sanitizesTool(text, "python3", name);
    if (!guardsGit && !guardsPython) return true;
    const scope = !/^test\s*\(/.test(blocks[0]) && setsAppleSdkVar(blocks[0], name) ? blocks : settingBlocks;
    for (const block of scope) {
      if (/\bgit\b/.test(block) && !guardsGit) return true;
      if (/\bpython3\b/.test(block) && !guardsPython) return true;
    }
  }
  return false;
}

test("every test that sets a fake SDKROOT or DEVELOPER_DIR unsets it before Apple xcrun shims like /usr/bin/git", () => {
  assert.ok(unguardedAppleSdkEnv('run([], { env: { SDKROOT: "/sdk/MacOSX.sdk" } });'));
  assert.ok(unguardedAppleSdkEnv('run([], { env: { "SDKROOT": "/sdk/MacOSX.sdk" } });'));
  assert.ok(unguardedAppleSdkEnv('process.env.SDKROOT = "/sdk/MacOSX.sdk";'));
  assert.ok(unguardedAppleSdkEnv('const env = { DEVELOPER_DIR: fakeDir };'));
  assert.ok(unguardedAppleSdkEnv('env["DEVELOPER_DIR"] = fakeDir;'));
  assert.ok(unguardedAppleSdkEnv('env.DEVELOPER_DIR = fakeDir;'));
  assert.ok(
    unguardedAppleSdkEnv(
      'test("mixed", () => { const py = "exec env -u SDKROOT python3 -c 1"; spawnSync("git", ["status"], { env: { SDKROOT: "/sdk" } }); });',
    ),
  );
  assert.ok(
    unguardedAppleSdkEnv(
      'const env = { ...process.env, SDKROOT: "/sdk" };\ntest("python", () => execSync("env -u SDKROOT python3 -c 1", { env }));\ntest("git", () => spawnSync("git", ["status"], { env }));',
    ),
  );
  assert.ok(!unguardedAppleSdkEnv('tool("git", "unset SDKROOT DEVELOPER_DIR\\nexec git \\"$@\\""); run([], { env: { SDKROOT: "/sdk/MacOSX.sdk" } });'));
  assert.ok(!unguardedAppleSdkEnv('exec env -u DEVELOPER_DIR python3 -c ""; const env = { DEVELOPER_DIR: fakeDir };'));
  assert.ok(!unguardedAppleSdkEnv('test("a", () => { execFileSync("git", ["grep"]); });\ntest("b", () => { const py = "exec env -u DEVELOPER_DIR python3"; const env = { DEVELOPER_DIR: fakeDir }; });'));
  const files = execFileSync("git", ["-C", repo, "ls-files", "-z", "*.test.mjs", "*.test.cjs", "*.test.js", "*.test.ts"], { encoding: "utf8", maxBuffer: 1 << 26 }).split("\0").filter((file) => file && file !== "scripts/lib/scratch-git.test.mjs" && existsSync(join(repo, file)));
  const unguarded = files.filter((file) => unguardedAppleSdkEnv(readFileSync(join(repo, file), "utf8")));
  assert.deepEqual(unguarded, [], "wrap git/python3 with unset SDKROOT/DEVELOPER_DIR (or env -u) so macOS /usr/bin shims never trigger the Command Line Tools installer popup");
});
