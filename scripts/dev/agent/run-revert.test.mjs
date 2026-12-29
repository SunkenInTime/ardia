import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import "../../lib/scratch-git.mjs";
import { applyEdit, parseMutants } from "./mutants.mjs";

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
  for (const name of ["dev/agent/run", "dev/agent/revert-check", "dev/agent/mutants.mjs", "dev/agent/repeat-check.mjs", "dev/agent/deadline", "lib/current-copy.sh"]) {
    mkdirSync(dirname(join(repo, "scripts", name)), { recursive: true });
    copyFileSync(join(here, "..", "..", name), join(repo, "scripts", name));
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
  const { cwd = repo } = typeof args[0] === "object" ? args.shift() : {};
  for (const file of [ghLog, ciLog, ciStatus]) rmSync(file, { force: true });
  const { CI: _, AC_LOCKED_AS: __, ...inherited } = process.env;
  const result = spawnSync(join(repo, "scripts/dev/agent", "run"), args, {
    cwd,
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

test("check.sh is refused, since a failed build inside it looks like a failed test", notWindows, () => {
  fresh(FIX);
  const { status, stderr, dispatch } = agentRun("--fail-on-revert", "src", "--", "scripts/check.sh", "test");
  assert.equal(status, 64, stderr);
  assert.match(stderr, /give it the cargo test command itself/);
  assert.equal(dispatch, undefined);
});

const mutantsFile = join(scratch, "mutants.txt");
const withMutants = (text, ...rest) => {
  writeFileSync(mutantsFile, text);
  return agentRun("--mutants", mutantsFile, ...rest);
};
const ended = (pid) =>
  spawnSync("bash", ["-c", 'for _ in $(seq 400); do state="$(ps -o stat= -p "$1")"; [[ -z "$state" || "$state" == Z* ]] && exit 0; sleep 0.05; done; exit 1', "-", pid]).status === 0;
const LIMITS = { "src/limit.txt": "low 10\nhigh 200\n", "src/unrelated.txt": "same\n", "test.sh": 'cat src/limit.txt; grep -qx "low 10" src/limit.txt && grep -qx "high 200" src/limit.txt\n' };

test("each mutant runs on its own, and the run passes only when the command notices them all", notWindows, () => {
  fresh(LIMITS);
  for (const committed of [false, true]) {
    if (committed) git("commit", "-qam", "limits");
    const { status, stderr, said, dispatch } = withMutants("== low limit\nsrc/limit.txt\n-10\n+11\n\n== both limits\n./src/limit.txt\n-low 10\n-high 200\n+gone\n", "--runner", "ubuntu", "--", ...TEST_COMMAND);
    assert.equal(status, 0, stderr + said);
    assert.match(said, /has to pass\nlow 10\nhigh 200\nmutants: 1 of 2: low limit\nlow 11\nhigh 200\nmutants: 2 of 2: both limits\ngone\n/);
    assert.match(said, /mutants: caught: low limit \(\d+ s\)\nmutants: caught: both limits \(\d+ s\)\nmutants: PROVEN: the command passes as it is and fails with each of 2 mutants\n$/);
    assert.match(dispatch, /inputs\[command\]=bash (\.agent-revert\.\w{8})\/check \1 bash test\.sh /);
  }
  assert.equal(readFileSync(join(repo, "src/limit.txt"), "utf8"), LIMITS["src/limit.txt"]);
  assert.equal(git("status", "--porcelain"), "", "nothing is left in this checkout");
});

test("a mutant that survives or doesn't run to its end fails the run, after the others had their turn", notWindows, () => {
  fresh({ ...LIMITS, "test.sh": 'grep -q stop src/limit.txt && exit 124; grep -q kill src/limit.txt && exit 137; grep -q build src/limit.txt && exit 101; grep -qx "low 10" src/limit.txt\n' });
  const { status, said } = withMutants("== high limit\nsrc/limit.txt\n-200\n+201\n== hangs\nsrc/limit.txt\n-high\n+stop\n== killed\nsrc/limit.txt\n-high\n+kill\n== no build\nsrc/limit.txt\n-high\n+build\n== low limit\nsrc/limit.txt\n-10\n+11\n", "--", ...TEST_COMMAND);
  assert.equal(status, 1, said);
  assert.match(said, /SURVIVED: high limit .*\nmutants: RAN OUT OF TIME .*: hangs .*\nmutants: DIDN'T RUN TO ITS END \(exit 137\): killed .*\nmutants: UNCLEAR \(exit 101 .*: no build .*\nmutants: caught: low limit .*\nmutants: NOT PROVEN: not caught: 4 of 5 mutants\n$/);
  fresh({ ...LIMITS, "test.sh": "exit 3\n" });
  const broken = withMutants("== low limit\nsrc/limit.txt\n-10\n+11\n", "--", ...TEST_COMMAND);
  assert.match(broken.said, /NOT PROVEN: the command already fails as it is \(exit 3\), so no mutant was tried/);
});

const watched = (env, run) => {
  const folder = mkdtempSync(join(scratch, "tmp-"));
  const set = { TMPDIR: folder, ...env };
  const before = Object.fromEntries(Object.keys(set).map((name) => [name, process.env[name]]));
  Object.assign(process.env, set);
  try {
    run();
    assert.deepEqual(readdirSync(folder).filter((name) => /^(agent-re|agent-run-(mutants|revert)|deadline)/.test(name)), []);
  } finally {
    for (const [name, value] of Object.entries(before)) {
      if (value === undefined) delete process.env[name];
      else process.env[name] = value;
    }
  }
};
const left = join(scratch, "left.pid");
const HANG = `{ sleep 300 & echo $! > "${left}"; wait; }`;
const stopsWhatItStarted = (check) =>
  watched({ AGENT_TEST_SECONDS: "2", AGENT_BUILD_SECONDS: "2" }, () => {
    rmSync(left, { force: true });
    check();
    assert.ok(ended(readFileSync(left, "utf8").trim()), "what the command started is still running");
  });
const withCargo = (script, run) => {
  const cargo = join(bin, "cargo");
  writeFileSync(cargo, `#!/bin/bash\nbuilds() { [ "\${!#}" = --no-run ]; }\n${script}`);
  chmodSync(cargo, 0o755);
  try {
    run();
  } finally {
    rmSync(cargo);
  }
};

test("a mutant that hangs is stopped with what it started, and the next one still runs", notWindows, () => {
  const hangs = "== hangs\nsrc/limit.txt\n-high\n+stop\n== low limit\nsrc/limit.txt\n-10\n+11\n";
  stopsWhatItStarted(() => {
    fresh({ ...LIMITS, "test.sh": `grep -q stop src/limit.txt && ${HANG}; grep -qx "low 10" src/limit.txt\n` });
    const { status, said } = withMutants(hangs, "--", ...TEST_COMMAND);
    assert.equal(status, 1, said);
    assert.match(said, /RAN OUT OF TIME \(limit \d+ s\): hangs .*\nmutants: caught: low limit/);
  });
  withCargo(`if builds "$@"; then grep -q stop src/limit.txt && ${HANG}; exit 0; fi\ngrep -qx "low 10" src/limit.txt || exit 101\n`, () =>
    stopsWhatItStarted(() => {
      fresh(LIMITS);
      const { status, said } = withMutants(hangs, "--", "cargo", "test", "--lib");
      assert.equal(status, 1, said);
      assert.match(said, /RAN OUT OF TIME WHILE BUILDING \(limit \d+ s\): hangs .*\nmutants: caught: low limit .*\nmutants: NOT PROVEN: not caught: 1 of 2 mutants\n$/);
    }),
  );
});

test("a build or test that hangs without the fix is stopped with what it started, and proves nothing", notWindows, () => {
  const reverted = '[ "$(cat src/limit.txt)" != 200 ]';
  const stops = (expected, ...command) =>
    stopsWhatItStarted(() => {
      fresh({ ...FIX, "test.sh": `! ${reverted} || ${HANG}\n` });
      const { status, said } = agentRun("--fail-on-revert", "src", "--", ...command);
      assert.equal(status, 1, said);
      assert.match(said, expected);
      assert.doesNotMatch(said, /: PROVEN/);
    });
  stops(/NOT PROVEN: without the fix the command ran out of time \(exit 124\), .* The limit here was \d+ s\n$/, ...TEST_COMMAND);
  withCargo(`builds "$@" && exit 0\n! ${reverted} || ${HANG}\n`, () => stops(/without the fix the command ran out of time/, "cargo", "test", "--lib"));
  withCargo(`! builds "$@" || ! ${reverted} || ${HANG}\n`, () => stops(/without the fix the build ran out of time \(limit \d+ s\), so the test never ran\n$/, "cargo", "test", "--lib"));
});

test("whatever may be building gets the build's longer limit", notWindows, () => {
  const slow = 'grep -qx 200 src/limit.txt || sleep 4\n';
  watched({ AGENT_TEST_SECONDS: "1", AGENT_BUILD_SECONDS: "60" }, () => {
    for (const proof of [["--fail-on-revert", "src"], ["--mutants", mutantsFile]]) {
      writeFileSync(mutantsFile, "== limit\nsrc/limit.txt\n-200\n+10\n");
      fresh({ ...FIX, "test.sh": `${slow}grep -qx 200 src/limit.txt\n` });
      if (proof[0] === "--fail-on-revert") {
        const script = agentRun(...proof, "--", ...TEST_COMMAND);
        assert.equal(script.status, 0, script.said);
      }
      withCargo(`if builds "$@"; then ${slow}exit 0; fi\ngrep -qx 200 src/limit.txt || exit 101\n`, () => {
        const cargo = agentRun(...proof, "--", "cargo", "test", "--lib");
        assert.equal(cargo.status, 0, cargo.said);
      });
    }
  });
});

test("a mutants file named from a subfolder is the one beside you", notWindows, () => {
  fresh({ ...LIMITS, "notes/x.mutants": "== low limit\nsrc/limit.txt\n-10\n+11\n", "x.mutants": "wrong file\n" });
  const { status, stderr, said } = agentRun({ cwd: join(repo, "notes") }, "--mutants", "x.mutants", "--", ...TEST_COMMAND);
  assert.equal(status, 0, stderr + said);
  assert.match(said, /caught: low limit/);
});

test("with cargo test, a mutant has to build, and the tests that caught it are named", notWindows, () => {
  const cargo = join(bin, "cargo");
  writeFileSync(cargo, `#!/bin/bash
grep -q broken src/limit.txt && [ "\${!#}" = --no-run ] && exit 101
[ "\${!#}" = --no-run ] && exit 0
grep -q 200 src/limit.txt && exit 0
for name in a b c d e; do echo "test limits::$name ... FAILED"; done
echo "test limits::f ... ok"
exit 101
`);
  chmodSync(cargo, 0o755);
  try {
    fresh(LIMITS);
    const { status, said } = withMutants("== high limit\nsrc/limit.txt\n-200\n+20\n== doesn't compile\nsrc/limit.txt\n-low\n+broken\n", "--", "cargo", "test", "--lib", "--", "--exact");
    assert.equal(status, 1, said);
    assert.match(said, /mutants: caught: high limit \(\d+ s\) by limits::a, limits::b, limits::c and 2 more\nmutants: DOESN'T BUILD: doesn't compile/);
    const doctests = withMutants("== high limit\nsrc/limit.txt\n-200\n+20\n", "--", "cargo", "test");
    assert.match(doctests.said, /NOT PROVEN: this cargo test also runs doctests/);
  } finally {
    rmSync(cargo);
  }
});

test("mutants that can't be applied are refused before anything is sent", notWindows, () => {
  fresh({ ...LIMITS, "src/twice.txt": "one one\n", "src/overlaps.txt": "111\n" });
  const refusals = [
    ["", /has no mutant/],
    ["src/limit.txt\n-10\n+11\n", /line 1 comes before the first "== name"/],
    ["== \n", /line 1 has no name/],
    ["== x\n-10\n+11\n", /line 2 needs a line with the file's path/],
    ["== x\nsrc/limit.txt\n+11\n", /line 3 adds text without a - line/],
    ["== x\nsrc/limit.txt\n", /"x" changes nothing/],
    ["== x\nsrc/limit.txt\n-12\n+11\n", /in src\/limit\.txt 0 times, not once/],
    ["== x\nsrc/twice.txt\n-one\n+two\n", /in src\/twice\.txt 2 times, not once/],
    ["== x\nsrc/overlaps.txt\n-11\n+2\n", /in src\/overlaps\.txt 2 times, not once/],
    ["== x\nsrc/limit.txt\n-\n+two\n", /0 times, not once/],
    ["== x\nsrc/limit.txt\n-10\n+10\n", /puts the same text back/],
    ["== x\nsrc/missing.txt\n-10\n+11\n", /src\/missing\.txt isn't a file in this checkout/],
    ["== x\nsrc\n-10\n+11\n", /src isn't a file/],
    ["== x\n../outside\n-10\n+11\n", /--mutants: .*Nothing was sent/],
  ];
  for (const [text, expected] of refusals) {
    const { status, stderr, dispatch } = withMutants(text, "--", ...TEST_COMMAND);
    assert.equal(status, 64, `${JSON.stringify(text)}: ${stderr}`);
    assert.match(stderr, expected);
    assert.equal(dispatch, undefined);
  }
  for (const args of [["--local"], ["--artifact", "out"], ["--fail-on-revert", "src"], ["--mutants", mutantsFile]]) {
    const { status, stderr, dispatch } = withMutants("== x\nsrc/limit.txt\n-10\n+11\n", ...args, "--", "true");
    assert.equal(status, 64, `${args}: ${stderr}`);
    assert.match(stderr, /--mutants/);
    assert.equal(dispatch, undefined);
  }
  assert.match(withMutants("== x\nsrc/limit.txt\n-10\n+11\n", "--", "scripts/check.sh", "test").stderr, /--mutants can't tell a failing test/);
  assert.match(agentRun("--mutants", join(scratch, "absent"), "--", "true").stderr, /takes one readable file/);
});

test("preparing a revert or mutants leaves no temporary folder behind, whether they're sent or refused", notWindows, () => {
  for (const [text, expected] of [["== x\nsrc/limit.txt\n-10\n+11\n", 0], ["== x\nsrc/limit.txt\n-12\n+11\n", 64], ["", 64]]) {
    watched({}, () => {
      fresh(LIMITS);
      const { status, stderr } = withMutants(text, "--", ...TEST_COMMAND);
      assert.equal(status, expected, stderr);
    });
  }
  for (const [path, expected] of [["src/limit.txt", 0], ["src/unrelated.txt", 64]]) {
    watched({}, () => {
      fresh(FIX);
      const { status, stderr } = agentRun("--fail-on-revert", path, "--", ...TEST_COMMAND);
      assert.equal(status, expected, stderr);
    });
  }
});

test("a mutant can change several places and files, delete text, and hold any characters", () => {
  const [mutant] = parseMutants("== two files\na.rs\n-  let x = \"$&\";\n+  let x = \"é$1\";\n-gone\nb.rs\n-one\n-\n-two\n+--three\n");
  assert.deepEqual(mutant.edits, [
    { file: "a.rs", before: '  let x = "$&";', after: '  let x = "é$1";' },
    { file: "a.rs", before: "gone", after: "" },
    { file: "b.rs", before: "one\n\ntwo", after: "--three" },
  ]);
  const text = applyEdit('fn a() {\n  let x = "$&";\n}\n', mutant.edits[0], mutant.name);
  assert.equal(text, 'fn a() {\n  let x = "é$1";\n}\n');
});

test("line endings of the mutants file and of the source don't have to match", () => {
  const written = "== x\na.rs\n-one\n-two\n+three\n+four\n";
  for (const manifest of [written, written.replaceAll("\n", "\r\n")]) {
    const [{ name, edits: [edit] }] = parseMutants(manifest);
    assert.deepEqual([name, edit], ["x", { file: "a.rs", before: "one\ntwo", after: "three\nfour" }]);
    assert.equal(applyEdit("0\none\ntwo\n", edit, name), "0\nthree\nfour\n");
    assert.equal(applyEdit("0\r\none\r\ntwo\r\n", edit, name), "0\r\nthree\r\nfour\r\n");
  }
});

const SOMETIMES = `n=0; until mkdir "$RUNS/$n" 2>/dev/null; do n=$((n + 1)); done; [ "$(cat src/limit.txt)" = 200 ] || [ $((n % 3)) != 1 ] || { echo "limit too low in run $n"; exit 1; }\n`;
const repeated = (files, ...args) => {
  fresh(files);
  const runs = mkdtempSync(join(scratch, "runs-"));
  let result;
  watched({ RUNS: runs }, () => (result = agentRun("--repeat", "24", "--at-once", "4", ...args)));
  return { ...result, tried: readdirSync(runs).length };
};

test("--repeat --compare counts a flaky test's failures with and without the change, and keeps both results for a card", notWindows, () => {
  for (const compare of ["src/limit.txt", "origin/main"]) {
    const { status, stderr, said, dispatch, tried } = repeated({ "src/limit.txt": "200\n", "flaky.sh": SOMETIMES }, "--busy", "1", "--compare", compare, "--", "bash", "flaky.sh");
    assert.equal(status, 0, stderr + said);
    assert.match(said, /repeat before: 8 of 24 runs failed\nrepeat before:   8x limit too low in run \d+\n[\s\S]*repeat after: 0 of 24 runs failed\n[\s\S]*repeat after: PROVEN: 8 of 24/);
    assert.match(dispatch, /inputs\[command\]=node (\.agent-revert\.\w{8})\/check\.mjs \1 24 4 1 bash flaky\.sh /);
    assert.equal(tried, 48, "24 runs for each side");
  }
  assert.equal(readFileSync(join(repo, "src/limit.txt"), "utf8"), "200\n", "the change stays here");
});

test("--repeat without --compare passes only when no run failed", notWindows, () => {
  assert.equal(repeated({ "src/limit.txt": "200\n", "flaky.sh": SOMETIMES }, "--", "bash", "flaky.sh").status, 0);
  const flaky = repeated({ "flaky.sh": SOMETIMES }, "--", "bash", "flaky.sh");
  assert.equal(flaky.status, 1, flaky.stderr);
  assert.match(flaky.said, /repeat now: 8 of 24 runs failed/);
});

test("--repeat refuses what it can't do before anything is sent", notWindows, () => {
  fresh(FIX);
  const refused = [
    [["--at-once", "4"], /belong to --repeat/],
    [["--compare", "src"], /belong to --repeat/],
    [["--repeat", "0"], /whole number from 1 to 5000/],
    [["--repeat", "5001"], /whole number from 1 to 5000/],
    [["--repeat", "5", "--fail-on-revert", "src"], /takes what to revert as --compare/],
    [["--repeat", "5", "--local"], /--repeat .*can't take --local/],
    [["--repeat", "5", "--compare", "../x"], /--compare takes a path inside the repository/],
    [["--repeat", "5", "--compare", "src/unrelated.txt"], /--compare src\/unrelated\.txt would revert no line/],
  ];
  for (const [args, expected] of refused) {
    const { status, stderr, dispatch } = agentRun(...args, "--", ...TEST_COMMAND);
    assert.equal(status, 64, `${args}: ${stderr}`);
    assert.match(stderr, expected);
    assert.equal(dispatch, undefined);
  }
  const wrapped = agentRun("--repeat", "5", "--", "scripts/check.sh", "test");
  assert.match(wrapped.stderr, /give it the cargo test command itself/);
});
