import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import "../lib/scratch-git.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const notWindows = { skip: process.platform === "win32" && "drives bash scripts" };
const scratch = realpathSync(mkdtempSync(join(tmpdir(), "agent-run-revert-")));
test.after(() => rmSync(scratch, { recursive: true, force: true }));

const [bin, repo, origin, ghLog, ciLog, ciStatus] = ["bin", "repo", "origin.git", "gh.log", "ci.log", "ci.result"].map((name) => join(scratch, name));
const git = (...args) => execFileSync("git", ["-C", repo, "-c", "user.name=t", "-c", "user.email=t@t", ...args], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] });
const put = (path, text) => {
  mkdirSync(dirname(join(repo, path)), { recursive: true });
  writeFileSync(join(repo, path), text);
};
const TEST_COMMAND = ["bash", "test.sh"];

if (process.platform !== "win32") {
  mkdirSync(bin);
  writeFileSync(
    join(bin, "gh"),
    `#!/bin/bash
echo "$*" >> "${ghLog}"
case "$*" in
  "auth token") ;;
  *dispatches*)
    for word in "$@"; do
      case "$word" in "inputs[sha]="*) sha=\${word#*=} ;; "inputs[command]="*) command=\${word#*=} ;; esac
    done
    tree=$(mktemp -d "${scratch}/ci.XXXXXX")
    git clone -q "${origin}" "$tree/checkout" 2>/dev/null && git -C "$tree/checkout" fetch -q origin "$sha" && git -C "$tree/checkout" checkout -q "$sha"
    if (cd "$tree/checkout" && bash -c "$command") > "${ciLog}" 2>&1; then echo success; else echo failure; fi > "${ciStatus}"
    echo '{"workflow_run_id": 5150, "html_url": "https://example.invalid/runs/5150"}' ;;
  *"actions/runs/5150 --jq"*) echo "completed $(cat "${ciStatus}")" ;;
  "run view 5150 --log") cat "${ciLog}" ;;
  *) exit 1 ;;
esac
`,
  );
  chmodSync(join(bin, "gh"), 0o755);
  for (const name of ["agent/run", "agent/revert-check", "lib/current-copy.sh"]) {
    mkdirSync(dirname(join(repo, "scripts", name)), { recursive: true });
    copyFileSync(join(here, "..", name), join(repo, "scripts", name));
  }
  put("src/limit.txt", "10\n");
  put("src/unrelated.txt", "same\n");
  put("test.sh", "[ -s src/limit.txt ]\n");
  execFileSync("git", ["init", "-q", "--bare", "-b", "main", origin]);
  git("init", "-q", "-b", "main");
  git("add", ".");
  git("commit", "-q", "-m", "init");
  git("remote", "add", "origin", origin);
  git("push", "-q", "-u", "origin", "main");
  git("switch", "-q", "-c", "topic");
}

function fresh(files) {
  git("checkout", "-q", "-f", "topic");
  git("reset", "-q", "--hard", "main");
  git("clean", "-qfd");
  for (const [path, text] of Object.entries(files)) put(path, text);
}

function agentRun(...args) {
  for (const file of [ghLog, ciLog, ciStatus]) rmSync(file, { force: true });
  const { CI: _, AC_LOCKED_AS: __, ...inherited } = process.env;
  const result = spawnSync(join(repo, "scripts", "agent", "run"), args, {
    cwd: repo,
    encoding: "utf8",
    timeout: 60_000,
    env: { ...inherited, PATH: `${bin}:${process.env.PATH}`, AC_RUN_FIRST_POLL: "0", AC_RUN_HOSTS: "", AC_RUN_MIN_FREE_GB: "0" },
  });
  const calls = existsSync(ghLog) ? readFileSync(ghLog, "utf8").split("\n") : [];
  return { ...result, said: existsSync(ciLog) ? readFileSync(ciLog, "utf8") : "", dispatch: calls.find((line) => line.includes("dispatches")) };
}

const FIX = { "src/limit.txt": "200\n", "test.sh": 'echo "limit $(cat src/limit.txt)"; [ "$(cat src/limit.txt)" = 200 ]\n' };

test("a test that passes with the fix and fails without it is proven, whether the fix is committed or not", notWindows, () => {
  fresh(FIX);
  for (const committed of [false, true]) {
    if (committed) git("commit", "-qam", "fix");
    const { status, stderr, said, dispatch } = agentRun("--fail-on-revert", "./src/", "--runner", "ubuntu", "--", ...TEST_COMMAND);
    assert.equal(status, 0, stderr + said);
    assert.match(said, /limit 200\n[\s\S]*1\t1\tsrc\/limit\.txt\n[\s\S]*limit 10\n[\s\S]*fail-on-revert: PROVEN/);
    assert.match(dispatch, /inputs\[command\]=bash (\.agent-revert\.\w{8})\/check \1 bash test\.sh /);
  }
  assert.equal(readFileSync(join(repo, "src/limit.txt"), "utf8"), "200\n", "the fix stays here");
  assert.equal(git("status", "--porcelain"), "", "nothing is left in this checkout");
});

test("a revert that changes no line is refused before anything is sent", notWindows, () => {
  fresh(FIX);
  for (const paths of [["src/unrelated.txt"], ["src/no-such-file"], ["src/limit.txt", "src/unrelated.txt"], ["src/*.txt"]]) {
    const { status, stderr, dispatch } = agentRun(...paths.flatMap((path) => ["--fail-on-revert", path]), "--", ...TEST_COMMAND);
    assert.equal(status, 64, stderr);
    assert.match(stderr, /would revert no line.*Nothing was sent/);
    assert.equal(dispatch, undefined);
  }
  fresh({});
  chmodSync(join(repo, "src/limit.txt"), 0o755);
  const mode = agentRun("--fail-on-revert", "src/limit.txt", "--", ...TEST_COMMAND);
  assert.match(mode.stderr, /would revert no line/, "a changed file mode is no line");
  chmodSync(join(repo, "src/limit.txt"), 0o644);
});

test("a test that still passes without the fix fails the run", notWindows, () => {
  fresh({ ...FIX, "test.sh": "[ -s src/limit.txt ]\n# changed\n" });
  const { status, stderr, said } = agentRun("--fail-on-revert", "src", "--", ...TEST_COMMAND);
  assert.equal(status, 1, stderr);
  assert.match(said, /NOT PROVEN: the command still passes without the fix/);
  assert.match(stderr, /CI run failed/);
});

test("arguments with spaces and quotes reach both runs unchanged", notWindows, () => {
  fresh({ ...FIX, "test.sh": 'printf "[%s]" "$@"; echo; [ "$(cat src/limit.txt)" = 200 ]\n' });
  const { status, said } = agentRun("--fail-on-revert", "src", "--", ...TEST_COMMAND, "two words", "it's $HOME");
  assert.equal(status, 0, said);
  assert.equal(said.split("[two words][it's $HOME]\n").length, 3, said);
});

test("--fail-on-revert refuses --local, --artifact and paths outside the repository", notWindows, () => {
  fresh(FIX);
  for (const args of [["--local", "--fail-on-revert", "src"], ["--artifact", "src/limit.txt", "--fail-on-revert", "src"], ["--host", "mini9", "--fail-on-revert", "src", "--artifact", "out"], ...["", ".", "./", "/etc", "../x", "src/../.."].map((path) => ["--fail-on-revert", path]), ["--fail-on-revert"]]) {
    const { status, stderr, dispatch } = agentRun(...args, "--", "true");
    assert.equal(status, 64, `${JSON.stringify(args)}: ${stderr}`);
    assert.match(stderr, /--fail-on-revert/);
    assert.equal(dispatch, undefined);
  }
});

test("a revert that would take a new file away is refused before anything is sent, and names the file", notWindows, () => {
  fresh({ ...FIX, "src/tests/new.txt": "new\n" });
  for (const committed of [false, true]) {
    if (committed) {
      git("add", ".");
      git("commit", "-qm", "fix");
    }
    for (const path of ["src", "src/tests/new.txt"]) {
      const { status, stderr, dispatch } = agentRun("--fail-on-revert", path, "--", ...TEST_COMMAND);
      assert.equal(status, 64, stderr);
      assert.ok(stderr.includes(`--fail-on-revert ${path} would take away src/tests/new.txt, which origin/main (`), stderr);
      assert.equal(dispatch, undefined);
    }
    assert.equal(agentRun("--fail-on-revert", "src/limit.txt", "--", ...TEST_COMMAND).status, 0, "the changed file on its own is fine");
  }
});

test("a command that fails with the fix, or doesn't run to its end without it, proves nothing", notWindows, () => {
  const cases = [
    ["exit 3\n", /already fails with the fix \(exit 3\)/],
    ['[ "$(cat src/limit.txt)" = 200 ] || no-such-program\n', /didn't run to its end \(exit 127\)/],
    ['[ "$(cat src/limit.txt)" = 200 ] || exit 130\n', /didn't run to its end \(exit 130\)/],
    ['[ "$(cat src/limit.txt)" = 200 ] || exit 124\n', /ran out of time \(exit 124\)/],
    ['[ "$(cat src/limit.txt)" = 200 ] || exit 101\n', /give 'cargo test \.\.\.' itself as the command/],
  ];
  for (const [script, expected] of cases) {
    fresh({ ...FIX, "test.sh": script });
    const { status, said } = agentRun("--fail-on-revert", "src", "--", ...TEST_COMMAND);
    assert.equal(status, 1, said);
    assert.match(said, expected);
    assert.doesNotMatch(said, /: PROVEN/);
  }
});

test("cargo test is proof only when the code without the fix still builds, whatever it prints", notWindows, () => {
  const cargo = join(bin, "cargo");
  const calls = join(scratch, "cargo.log");
  const run = (builds, ...command) => {
    writeFileSync(cargo, `#!/bin/bash\necho "$*" >> "${calls}"\necho "error: could not compile, says the test"\n[ "$(cat src/limit.txt)" = 200 ] && exit 0\n[ "\${!#}" = --no-run ] && exit ${builds ? 0 : 101}\nexit 101\n`);
    chmodSync(cargo, 0o755);
    rmSync(calls, { force: true });
    fresh(FIX);
    const { status, said } = agentRun("--fail-on-revert", "src", "--", ...command);
    return { status, said, calls: existsSync(calls) ? readFileSync(calls, "utf8").trim().split("\n") : [] };
  };
  try {
    const proven = run(true, "env", "A=b", "cargo", "+nightly", "test", "-p", "demo", "--lib", "limit", "--", "--exact");
    assert.equal(proven.status, 0, proven.said);
    assert.match(proven.said, /: PROVEN: .*\(exit 101\)/);
    assert.deepEqual(proven.calls, ["+nightly test -p demo --lib limit -- --exact", "+nightly test -p demo --lib limit --no-run", "+nightly test -p demo --lib limit -- --exact"]);
    const broken = run(false, "env", "--", "cargo", "t", "--test", "limit");
    assert.equal(broken.status, 1, broken.said);
    assert.match(broken.said, /NOT PROVEN: without the fix the code doesn't build/);
    assert.deepEqual(broken.calls, ["t --test limit", "t --test limit --no-run"]);
    for (const command of [["cargo", "test", "limit"], ["cargo", "test", "--doc"], ["cargo", "test", "limit", "--", "--lib"]]) {
      const doctests = run(true, ...command);
      assert.equal(doctests.status, 1, doctests.said);
      assert.match(doctests.said, /NOT PROVEN: this cargo test also runs doctests/);
      assert.deepEqual(doctests.calls, []);
    }
    const shifted = run(true, "bash", "-c", 'shift; "$@"', "bash", "--lib", "cargo", "test");
    assert.match(shifted.said, /NOT PROVEN: exit 101 is also how cargo reports code that doesn't build/);
    assert.deepEqual(shifted.calls, ["test", "test"], "a wrapped cargo test gets no build of its own");
    const named = run(true, ...TEST_COMMAND, "--", "cargo", "test");
    assert.equal(named.status, 0, named.said);
    assert.match(named.said, /: PROVEN: .*\(exit 1\)/);
    const wrapped = run(true, "bash", "-c", "cargo test limit");
    assert.match(wrapped.said, /NOT PROVEN: exit 101 is also how cargo reports code that doesn't build/);
  } finally {
    rmSync(cargo);
  }
});

test("deleted and binary files are reverted, and neither run sees the check's own files", notWindows, () => {
  const clean = "git ls-files | grep -q agent-revert && exit 9; ls -d .agent-revert* 2>/dev/null && exit 9; [ -z \"$AGENT_REVERT_FROM\" ] || exit 9; ";
  fresh({});
  put("src/blob.bin", Buffer.from([0, 1, 2, 255]));
  git("add", ".");
  git("commit", "-qm", "blob");
  git("push", "-q", "origin", "topic:main");
  put("src/blob.bin", Buffer.from([0, 9, 9, 9, 255]));
  put("test.sh", `${clean}[ "$(wc -c < src/blob.bin)" -eq 5 ] && [ ! -e src/unrelated.txt ]\n`);
  rmSync(join(repo, "src/unrelated.txt"));
  try {
    const { status, stderr, said } = agentRun("--fail-on-revert", "src", "--", ...TEST_COMMAND);
    assert.equal(status, 0, stderr + said);
    assert.match(said, /-\t-\tsrc\/blob\.bin/);
    assert.match(said, /PROVEN: .*\(exit 1\)/);
  } finally {
    git("push", "-qf", "origin", "main");
  }
});

test("gpui-checks.sh is refused, since a failed build inside it looks like a failed test", notWindows, () => {
  fresh(FIX);
  const { status, stderr, dispatch } = agentRun("--fail-on-revert", "src", "--", "scripts/gpui-checks.sh", "test");
  assert.equal(status, 64, stderr);
  assert.match(stderr, /give it the cargo test command itself/);
  assert.equal(dispatch, undefined);
});
