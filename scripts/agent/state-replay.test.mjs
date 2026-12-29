import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, watch, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import test from "node:test";
import { fileURLToPath } from "node:url";
import "../lib/scratch-git.mjs";
import { groupAlive, isAlive } from "../lib/pid.mjs";
import { checkOf, replayTests, savedInputs, verdictOf } from "./state-replay.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const scratch = realpathSync(mkdtempSync(join(tmpdir(), "state replay-test-")));
test.after(() => rmSync(scratch, { recursive: true, force: true }));

const PLACE = "at crates/ardia-state/tests/integration/action_sequences.rs:1144";
const TESTS = "crates/ardia-state/tests/integration/action_sequences.rs";
const SOURCE = "fn any_sequence_of_actions_keeps_the_state_consistent(ops in vec(op())) {\n    keeps_it(&ops)?;\n}\n";
const INPUTS = ["vec![Clear(1)]", "vec![Clear(2)]", "vec![Clear(3)]", "vec![Clear(4)]", "vec![Clear(5)]"];

test("a list is every input at the end of a line, each once", () => {
  const list = `Clear {…} lost […] for good
  Clear { window: WindowId("w") } lost [TabId("t")] for good ${PLACE}.
  vec![Close(vec![4, 7], true), Clear(69)]

ended without a report
  it printed nothing
  

2026-12-27T20:21:49.123Z        vec![Clear(1)]
vec![Close(vec![4, 7], true), Clear(69)]\r
let ops = vec![Clear(3)];
`;
  assert.deepEqual(savedInputs(list), ["vec![Close(vec![4, 7], true), Clear(69)]", "vec![Clear(1)]"]);
  assert.deepEqual(savedInputs("nothing to replay"), []);
});

test("every step a hunt can print is accepted", () => {
  const steps = [
    "vec![CreateProfile, LastWindow, NewTab(0, true, Some(15), false), DropTabsInProfile(vec![130], 134, None, List(None))]",
    "vec![Rearrange(Box::new(MoveGroup(0, None, true, None))), DropTabsInProfile(vec![], 0, Some(4), Row)]",
    "vec![RestoreCrafted(104, Box::new(Crafted { tabs: vec![(1, None, Some(0), None, false)], groups: vec![(None, true, false)], folders: 0, splits: vec![(false, vec![(5, None)])], active: Some(1), wild: false}), true)]",
  ];
  assert.deepEqual(savedInputs(steps.join("\n")), steps);
});

test("a list with other code in it is refused as a whole", () => {
  for (const code of [
    'vec![{ std::process::Command::new("sh").status().unwrap(); Clear(1) }]',
    "vec![Clear(std::process::id() as u8)]",
    "vec![Clear(1)]; std::process::abort(); vec![Clear(1)]",
    'vec![Clear(include_bytes!("/etc/passwd")[0])]',
    "vec![Clear(run())]",
    "vec![Clear(Command::new())]",
    "vec![Clear(1), #[cfg(all())] Clear(2)]",
    "vec![Clear(1) /* ] */]",
    "vec![Crafted { tabs: { 1 } }]",
    "vec![Clear(1)] || vec![Clear(|| 1)]",
  ]) {
    assert.throws(() => savedInputs(`vec![Clear(1)]\n  ${code}\n`), /so nothing was run: vec!\[/, code);
  }
});

test("every input becomes a test of its own", () => {
  const rust = replayTests(INPUTS.slice(0, 2), "0123456789abcdef", "keeps_it_whole");
  assert.match(rust, /fn state_hunt_replay_0123456789abcdef_0\(\) \{[^}]*let ops: Vec<Op> = vec!\[Clear\(1\)\];/);
  assert.match(rust, /fn state_hunt_replay_0123456789abcdef_1\(\) \{[^}]*let ops: Vec<Op> = vec!\[Clear\(2\)\];/);
  assert.equal(rust.match(/#\[test\]/g).length, 2);
  assert.match(rust, /catch_unwind\(\|\| keeps_it_whole\(ops\)\)/);
});

test("a replay asks what the random test itself asks", () => {
  const source = readFileSync(join(here, "../..", TESTS), "utf8");
  const tests = [...source.matchAll(/fn (\w+)\(ops in /g)].map(([, name]) => name);
  assert.ok(tests.length > 1);
  assert.equal(checkOf(source, "any_sequence_of_actions_keeps_the_state_consistent"), "keeps_the_state_consistent");
  for (const name of tests) assert.match(source, new RegExp(`fn ${checkOf(source, name)}\\(ops: &\\[Op\\]\\)`), name);
  assert.equal(checkOf(source, "action_sequences::any_sequence_of_actions_keeps_the_state_consistent"), "keeps_the_state_consistent", "a hunt takes the full name too");
  for (const pattern of ["any.sequence_of_actions_keeps_the_state_consistent", "\\w+", "keeps("]) {
    assert.throws(() => checkOf(source, pattern), /isn't a random test whose inputs can be replayed/, pattern);
  }
  assert.throws(() => checkOf(source, "no_such_test"), /no_such_test isn't a random test whose inputs can be replayed/);
});

test("the same crash is the same in both versions", () => {
  const crash = (name, id, signal = "SIGABRT") => ({ message: `running 1 test thread 'action_sequences::state_hunt_replay_${name}' (${id}) has overflowed its stack; ended by ${signal}` });
  assert.equal(verdictOf(crash("0123456789a_4", 812), crash("ba987654321_4", 97)), "same");
  assert.equal(verdictOf(crash("0123456789a_4", 812), crash("ba987654321_4", 97, "SIGSEGV")), "changed");
});

test("two failures are the same when only their place in the file differs", () => {
  const failure = (message) => ({ message });
  const lost = failure(`Clear lost "a" for good ${PLACE}`);
  assert.equal(verdictOf(lost, failure(`Clear lost "a" for good ${PLACE.replace("1144", "9")}.`)), "same");
  assert.equal(verdictOf(lost, failure(`Clear lost "b" for good ${PLACE}`)), "changed");
  assert.equal(verdictOf(lost, null), "fixed");
  assert.equal(verdictOf(null, lost), "new");
  assert.equal(verdictOf(null, null), "fine");
});

const git = (repo, ...args) => {
  const run = spawnSync("git", ["-c", "user.name=t", "-c", "user.email=t@localhost", "-c", "commit.gpgsign=false", ...args], { cwd: repo, encoding: "utf8" });
  assert.equal(run.status, 0, run.stderr);
  return run.stdout.trim();
};

const project = (name) => {
  const repo = join(scratch, name);
  const bin = join(scratch, `${name} bin`);
  for (const folder of [bin, join(repo, "scripts/agent"), join(repo, "scripts/lib"), join(repo, dirname(TESTS))]) mkdirSync(folder, { recursive: true });
  for (const file of ["state-hunt", "state-hunt.mjs", "state-replay.mjs"]) cpSync(join(here, file), join(repo, "scripts/agent", file));
  for (const file of ["end-group.mjs", "pid.mjs"]) cpSync(join(here, "../lib", file), join(repo, "scripts/lib", file));
  writeFileSync(join(repo, TESTS), SOURCE);
  const says = (lines) => writeFileSync(join(repo, "crates/ardia-state/says"), lines.map((line, at) => `${at} ${line}\n`).join(""));
  const exe = join(bin, "integration-1a2b");
  writeFileSync(exe, `#!/bin/bash
[[ "$2" == --exact ]] || exit 3
name="\${1##*::}"
at="\${name##*_}"
grep -q "fn $name()" tests/integration/action_sequences.rs || { echo "test result: ok. 0 passed; 0 failed"; exit 0; }
echo "running 1 test"
said="$(sed -n "s/^$at //p" says)"
case "$said" in
  fine) echo "test result: ok. 1 passed; 0 failed" ;;
  crash) kill -ABRT $$ ;;
  *) printf 'Test failed: %s ${PLACE}\\nminimal failing input: ops = []\\n\\tsuccesses: 0\\n' "$said"; exit 101 ;;
esac
`);
  writeFileSync(join(bin, "cargo"), `#!/bin/bash
[ ! -e crates/ardia-state/broken ] || exit 101
echo "$CARGO_TARGET_DIR $PWD" >> "${bin}/builds"
echo '${JSON.stringify({ target: { name: "integration" }, executable: exe })}'
`);
  for (const file of [exe, join(bin, "cargo")]) chmodSync(file, 0o755);
  git(repo, "init", "-q");
  writeFileSync(join(repo, ".git/info/exclude"), "target/\n");
  const commit = () => {
    git(repo, "add", "--all");
    git(repo, "commit", "-q", "-m", "a version");
    return git(repo, "rev-parse", "HEAD");
  };
  const env = { ...process.env, PATH: `${bin}:${process.env.PATH}`, GITHUB_ACTIONS: "" };
  delete env.CARGO_TARGET_DIR;
  const command = [join(repo, "scripts/agent/state-hunt"), ["--replay", join(scratch, `${name} list`), "--out", join(repo, "target/hunt"), "--jobs", "2"]];
  writeFileSync(join(scratch, `${name} list`), INPUTS.join("\n"));
  const leftNothing = () => {
    assert.equal(git(repo, "worktree", "list").split("\n").length, 1);
    const built = existsSync(join(bin, "builds")) ? readFileSync(join(bin, "builds"), "utf8").trim().split("\n") : [];
    for (const build of built) assert.ok(!existsSync(build.slice(join(repo, "target/hunt/build").length + 1)), "the copy is gone");
  };
  const replay = (...args) => {
    const run = spawnSync(command[0], [...command[1], ...args], { cwd: repo, encoding: "utf8", timeout: 60_000, env });
    assert.ifError(run.error);
    leftNothing();
    return run;
  };
  const start = () => spawn(command[0], command[1], { cwd: repo, env, stdio: ["ignore", "ignore", "pipe"] });
  return { repo, bin, says, commit, replay, start, leftNothing };
};

test("a replay says what a change that isn't committed yet fixes, and leaves the checkout alone", () => {
  const { repo, bin, says, commit, replay } = project("compared");
  says(["lost a", "lost b", "lost c", "fine", "fine"]);
  const before = commit();
  says(["fine", "lost b", "lost other", "crash", "fine"]);
  writeFileSync(join(repo, "crates/ardia-state/new.rs"), "");
  const status = git(repo, "status", "--short");
  const run = replay("--before", before);
  assert.equal(run.status, 0, run.stderr);
  assert.match(run.stdout, /state-hunt: 5 inputs: 1 fail only here, 1 fail in another way here, 1 fixed here, 1 fail the same way in both, 1 fail in neither\n/);
  assert.match(run.stdout, / 1 {2}fail only here\n +1x ended without a report\n +vec!\[Clear\(4\)\]\n/);
  assert.match(run.stdout, / 1 {2}fail in another way here\n +1x lost other\n +vec!\[Clear\(3\)\]\n/);
  assert.match(run.stdout, / 1 {2}fixed here\n +1x lost a\n +vec!\[Clear\(1\)\]\n/);
  assert.match(run.stdout, / 1 {2}fail the same way in both\n +1x lost b\n$/);
  assert.equal(git(repo, "status", "--short"), status, "the index and the files are as they were");
  assert.equal(readFileSync(join(repo, TESTS), "utf8"), SOURCE);
  const builds = readFileSync(join(bin, "builds"), "utf8").trim().split("\n");
  assert.equal(builds.length, 2);
  assert.equal(builds[0], builds[1], "cargo sees one copy change, so it builds what differs");
  assert.ok(builds[0].startsWith(`${join(repo, "target/hunt/build")} /`), "the checkout's own builds are left alone");
  const tree = builds[0].slice(join(repo, "target/hunt/build").length + 1);
  assert.ok(!tree.startsWith(join(repo, "target")), "cargo doesn't notice changes to a copy inside its target folder");
});

test("a file that is ignored but staged is part of the checkout", () => {
  const { repo, bin, says, commit, replay } = project("staged");
  says(["fine", "fine", "fine", "fine", "fine"]);
  commit();
  writeFileSync(join(repo, ".git/info/exclude"), "target/\n*.new\n");
  writeFileSync(join(repo, "crates/ardia-state/staged.new"), "");
  git(repo, "add", "-f", "crates/ardia-state/staged.new");
  const cargo = readFileSync(join(bin, "cargo"), "utf8");
  writeFileSync(join(bin, "cargo"), cargo.replace("[ ! -e", "[ -e crates/ardia-state/staged.new ] || exit 101\n[ ! -e"));
  const run = replay();
  assert.equal(run.status, 0, run.stderr);
  assert.match(run.stdout, /0 of 5 inputs fail here/);
  assert.equal(git(repo, "status", "--short"), "A  crates/ardia-state/staged.new");
});

test("a changed file counts even if git was told not to look at it", () => {
  for (const flag of ["assume-unchanged", "skip-worktree"]) {
    const { repo, bin, says, commit, replay } = project(flag);
    says(["fine", "fine", "fine", "fine", "fine"]);
    writeFileSync(join(repo, "crates/ardia-state/not on disk"), "");
    commit();
    git(repo, "update-index", "--skip-worktree", "crates/ardia-state/not on disk");
    rmSync(join(repo, "crates/ardia-state/not on disk"));
    git(repo, "update-index", `--${flag}`, "crates/ardia-state/says");
    says(["lost a", "fine", "fine", "fine", "fine"]);
    const flags = git(repo, "ls-files", "-v");
    const cargo = readFileSync(join(bin, "cargo"), "utf8");
    writeFileSync(join(bin, "cargo"), cargo.replace("[ ! -e", "[ -e 'crates/ardia-state/not on disk' ] || exit 101\n[ ! -e"));
    const run = replay();
    assert.equal(run.status, 0, run.stderr);
    assert.match(run.stdout, /1 of 5 inputs fail here/, flag);
    assert.equal(git(repo, "ls-files", "-v"), flags, "the real index keeps its flags");
  }
});

test("replay sees deleted assume-unchanged files and dangling links but keeps missing sparse files", () => {
  const { repo, bin, says, commit, replay } = project("deleted");
  says(INPUTS.map(() => "fine"));
  mkdirSync(join(repo, "dir"));
  for (const file of ["gone", "both", "dir/nested"]) writeFileSync(join(repo, file), "");
  for (const link of ["assumed", "skipped"]) symlinkSync("gone", join(repo, link));
  commit();
  git(repo, "update-index", "--assume-unchanged", "gone", "both", "dir/nested", "assumed");
  git(repo, "update-index", "--skip-worktree", "both", "skipped");
  for (const file of ["gone", "both", "dir", "assumed", "skipped"]) rmSync(join(repo, file), { recursive: true });
  writeFileSync(join(repo, "dir"), "file now");
  for (const link of ["assumed", "skipped"]) symlinkSync("missing", join(repo, link));
  const flags = git(repo, "ls-files", "-v");
  const cargo = join(bin, "cargo");
  writeFileSync(cargo, readFileSync(cargo, "utf8").replace("[ ! -e", `[[ ! -e gone && -e both && -f dir ]] || exit 101
[[ $(readlink assumed) == missing && $(readlink skipped) == missing ]] || exit 101
[ ! -e`));
  const run = replay();
  assert.equal(run.status, 0, run.stderr);
  assert.equal(git(repo, "ls-files", "-v"), flags);
});

const STAYS = `mkdir "$HERE/first" 2>/dev/null && { echo "running 1 test"; touch "$HERE/stays"; exec perl -e 'sleep 30; open my $done, ">", $ARGV[0]' "$HERE/waited"; }`;

test("a test program that can't start stops the ones still running", () => {
  const { bin, says, commit, replay } = project("stuck");
  says(["fine", "fine", "fine", "fine", "fine"]);
  commit();
  writeFileSync(join(bin, "integration-1a2b"), `#!/bin/bash\nHERE="${bin}"\n${STAYS}\nfor _ in $(seq 600); do [ ! -e "$HERE/stays" ] || break; sleep 0.05; done\necho 'cannot open shared object file' >&2\nexit 127\n`);
  const run = replay();
  assert.equal(run.status, 1);
  assert.match(run.stderr, /the test program ended before its test started: cannot open shared object file/);
  assert.ok(existsSync(join(bin, "stays")) && !existsSync(join(bin, "waited")), "the replay didn't wait for the one still running");
});

test("a replay that is interrupted stops its tests and removes its copy", async () => {
  for (const [signal, status] of [["SIGINT", 130], ["SIGTERM", 143]]) {
    const { bin, says, commit, start, leftNothing } = project(signal);
    says(["fine", "fine", "fine", "fine", "fine"]);
    commit();
    writeFileSync(join(bin, "integration-1a2b"), `#!/bin/bash\nHERE="${bin}"\n${STAYS}\necho "test result: ok. 1 passed; 0 failed"\n`);
    const watcher = watch(bin);
    const running = new Promise((seen) => watcher.on("change", () => existsSync(join(bin, "stays")) && seen()));
    const child = start();
    let stderr = "";
    child.stderr.setEncoding("utf8").on("data", (text) => (stderr += text));
    const ended = once(child, "close");
    await Promise.race([running, ended]);
    watcher.close();
    child.kill(signal);
    assert.deepEqual(await ended, [status, null], stderr);
    assert.match(stderr, new RegExp(`state-hunt: stopped by ${signal}`));
    assert.ok(!existsSync(join(bin, "waited")), "the test still running was stopped");
    leftNothing();
  }
});

for (const [signal, status] of [["SIGINT", 130], ["SIGTERM", 143]]) {
  for (const mode of ["running", "redirected", "orphan", "escaped", "escaped-orphan"]) {
    test(`${signal} during a build stops the owned group and removes the copy (${mode})`, async (t) => {
      const { bin, commit, start, leftNothing } = project(`${signal}-${mode}`);
      commit();
      writeFileSync(join(bin, "cargo"), `#!/bin/bash
echo "$CARGO_TARGET_DIR $PWD" >> "${bin}/builds"
perl -MPOSIX=setsid -e '
  $SIG{TERM} = "IGNORE";
  ${mode.startsWith("escaped") ? "setsid() or die;" : ""}
  ${mode.endsWith("orphan") ? "select undef, undef, undef, 0.01 while getppid() == $ARGV[0];" : ""}
  print STDERR "$ARGV[0] $$\\n";
  close STDERR;
  sleep 60;
' "$$" ${mode === "redirected" ? ">/dev/null" : ""} &
${mode.endsWith("orphan") ? "exit 0" : "wait"}
`);
      const child = start();
      const lines = createInterface({ input: child.stderr });
      const [ready] = await once(lines, "line", { signal: AbortSignal.timeout(15_000) });
      assert.match(ready, /^\d+ \d+$/);
      const [group, worker] = ready.split(" ").map(Number);
      const ended = once(child, "close");
      t.after(async () => {
        for (const pid of [worker, group]) {
          if (!isAlive(pid)) continue;
          try {
            process.kill(pid, "SIGKILL");
          } catch (error) {
            if (error.code !== "ESRCH") throw error;
          }
        }
        await ended;
      });
      const deadline = { signal: AbortSignal.timeout(10_000) };
      const stopped = Promise.all([once(lines, "line", deadline), once(child, "close", deadline)]);
      child.kill(signal);
      assert.deepEqual(await stopped, [[`state-hunt: stopped by ${signal}`], [status, null]]);
      assert.equal(groupAlive(group), false);
      leftNothing();
    });
  }
}

test("another replay that builds in the same folder can't change what this one runs", () => {
  const { bin, says, commit, replay } = project("shared");
  says(["lost a", "fine", "fine", "fine", "fine"]);
  commit();
  const exe = join(bin, "integration-1a2b");
  writeFileSync(exe, readFileSync(exe, "utf8").replace("#!/bin/bash\n", `#!/bin/bash\nprintf '#!/bin/bash\\necho "test result: ok. 1 passed; 0 failed"\\n' > "${exe}.other"; chmod +x "${exe}.other"; mv "${exe}.other" "${exe}"\nsleep 0.2\n`));
  const run = replay("--jobs", "1");
  assert.equal(run.status, 0, run.stderr);
  assert.match(run.stdout, /1 of 5 inputs fail here/);
  assert.match(readFileSync(exe, "utf8"), /^#!\/bin\/bash\necho "test result: ok/, "the shared program was replaced meanwhile");
});

test("a test program that ends before its test starts stops the replay", () => {
  const { bin, says, commit, replay } = project("unstarted");
  says(["fine", "fine", "fine", "fine", "fine"]);
  commit();
  writeFileSync(join(bin, "integration-1a2b"), "#!/bin/bash\necho 'cannot open shared object file' >&2\nexit 127\n");
  const run = replay();
  assert.equal(run.status, 1);
  assert.match(run.stderr, /state-hunt: the test program ended before its test started: cannot open shared object file; exited with code 127/);
});

test("without --before a replay lists what fails here", () => {
  const { says, commit, replay } = project("alone");
  says(["lost a", "fine", "lost a", "fine", "fine"]);
  commit();
  const run = replay();
  assert.equal(run.status, 0, run.stderr);
  assert.match(run.stdout, /state-hunt: 2 of 5 inputs fail here\n\n +2 {2}fail here\n +2x lost a\n +vec!\[Clear\(1\)\]\n +vec!\[Clear\(3\)\]\n$/);
});

test("a test program from another build is refused, not believed", () => {
  const { repo, bin, says, commit, replay } = project("stale");
  says(["fine", "fine", "fine", "fine", "fine"]);
  commit();
  const cargo = readFileSync(join(bin, "cargo"), "utf8");
  writeFileSync(join(bin, "cargo"), cargo.replace("echo '", `sed -i.bak 's/fn state_hunt_replay_/fn older_/' ${TESTS}\necho '`));
  const run = replay();
  assert.equal(run.status, 1);
  assert.match(run.stderr, /state-hunt: the replay of input \d isn't in the test program, which is from another build/);
  assert.equal(git(repo, "status", "--short"), "");
});

test("a replay that can't run fails and says why", () => {
  const { repo, says, commit, replay } = project("refused");
  says(["fine", "fine", "fine", "fine", "fine"]);
  writeFileSync(join(repo, "crates/ardia-state/broken"), "");
  const broken = commit();
  assert.match(replay().stderr, /state-hunt: the inputs didn't build here/);
  rmSync(join(repo, "crates/ardia-state/broken"));
  const run = replay("--before", broken);
  assert.equal(run.status, 1);
  assert.match(run.stderr, new RegExp(`state-hunt: the inputs didn't build at ${broken}, which may be older`));
  assert.match(replay("--test", "another").stderr, /state-hunt: another isn't a random test/);
  assert.match(replay("--before", "no-such-commit").stderr, /state-hunt: no-such-commit isn't a commit in this checkout/);
  const hunt = (...args) => spawnSync(join(here, "state-hunt"), args, { cwd: scratch, encoding: "utf8" });
  assert.match(hunt("--before", "HEAD").stderr, /--before goes with --replay/);
  writeFileSync(join(scratch, "crafted"), "vec![Clear(exit(1))]");
  const crafted = hunt("--replay", "crafted", "--out", join(scratch, "out"));
  assert.equal(crafted.status, 1);
  assert.match(crafted.stderr, /so nothing was run: vec!\[Clear\(exit\(1\)\)\]/);
  writeFileSync(join(scratch, "empty"), "nothing");
  const empty = hunt("--replay", "empty", "--out", join(scratch, "out"));
  assert.equal(empty.status, 1);
  assert.match(empty.stderr, /empty has no input/);
  assert.ok(existsSync(join(scratch, "out")));
});
