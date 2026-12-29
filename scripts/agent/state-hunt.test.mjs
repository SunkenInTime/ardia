import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { asRust, grouped, howItEnded, kindOf, readRun } from "./state-hunt.mjs";

const script = join(dirname(fileURLToPath(import.meta.url)), "state-hunt");
const scratch = mkdtempSync(join(tmpdir(), "state-hunt-test-"));
test.after(() => rmSync(scratch, { recursive: true, force: true }));

const at = "at crates/ardia-state/tests/integration/action_sequences.rs:1144.";
const LOST = `MoveTab { tab: TabId("tab-test-2"), window: WindowId("w-test-4"), index: 0 } lost [TabId("tab-test-6")] for good ${at}`;
const report = (message, input, successes) => `
running 1 test
test action_sequences::any_sequence_of_actions_keeps_the_state_consistent ... FAILED

thread 'action_sequences::any_sequence_of_actions_keeps_the_state_consistent' (7) panicked at crates/ardia-state/tests/integration/action_sequences.rs:1062:1:
Test failed: ${message}
minimal failing input: ops = ${input}
\tsuccesses: ${successes}
\tlocal rejects: 0
\tglobal rejects: 0

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 1113 filtered out; finished in 0.88s
`;
const CLEAR = "[\n    Close(\n        [\n            44,\n            7,\n        ],\n        true,\n    ),\n    Clear(\n        69,\n    ),\n]";
const passed = (n) => `test result: ok. ${n} passed; 0 failed; 0 ignored; 0 measured; 1113 filtered out; finished in 9.1s\n`;

test("a kind leaves out what differs between two failures of one cause", () => {
  assert.equal(kindOf(LOST), "MoveTab {…} lost […] for good");
  const shared = (key, window) => `different entries share a key: ("tab", ProfileId("default"), "${key}"), [(true, WindowId("${window}"), Some("https://a.com/(x"))]`;
  assert.equal(kindOf(shared("tab-test-2", "w-1")), "different entries share a key: (…), […]");
  assert.equal(kindOf(shared("tab-test-2", "w-1")), kindOf(shared("tab-test-c", 'w-\\"2')));
  assert.equal(kindOf('window w-test-12 shows "https://b.org"'), 'window w-test-N shows "…"');
  assert.notEqual(kindOf(LOST), kindOf(LOST.replace("MoveTab", "CloseTabs")));
});

test("an input is printed as Rust that builds in action_sequences.rs", () => {
  assert.equal(asRust(CLEAR), "vec![Close(vec![44, 7], true), Clear(69)]");
  const nested = "[\n    Rearrange(\n        DropPinnedRows(\n            [\n                8,\n            ],\n            None,\n        ),\n    ),\n    Rearrange(\n        Pin(\n            0,\n            1,\n        ),\n    ),\n    CreateProfile,\n]";
  assert.equal(asRust(nested), "vec![Rearrange(Box::new(DropPinnedRows(vec![8], None))), Rearrange(Box::new(Pin(0, 1))), CreateProfile]");
  const crafted = "[\n    RestoreCrafted(\n        104,\n        Crafted {\n            tabs: [\n                (\n                    1,\n                    None,\n                ),\n            ],\n            groups: [],\n            wild: false,\n        },\n        true,\n    ),\n]";
  assert.equal(asRust(crafted), "vec![RestoreCrafted(104, Box::new(Crafted { tabs: vec![(1, None)], groups: vec![], wild: false}), true)]");
});

test("a run says how many sequences it tried and what failed", () => {
  assert.deepEqual(readRun(passed(1), 1500), { missing: false, sequences: 1500 });
  assert.deepEqual(readRun(passed(0), 1500), { missing: true, sequences: 0 });
  const failed = readRun(report(LOST, CLEAR, 312), 1500);
  assert.equal(failed.sequences, 313);
  assert.deepEqual(failed.failure, { kind: "MoveTab {…} lost […] for good", message: LOST, input: "vec![Close(vec![44, 7], true), Clear(69)]" });
});

test("a run that dies without a report still counts as a failure", () => {
  const { sequences, failure } = readRun("running 1 test\nthread 'main' has overflowed its stack\n", 1500, "ended by SIGABRT");
  assert.equal(sequences, 0);
  assert.equal(failure.kind, "ended without a report");
  assert.match(failure.message, /overflowed its stack; ended by SIGABRT$/);
  assert.equal(readRun("", 1500).failure.message, "it printed nothing");
});

test("a run that ends badly after its summary is a failure too", () => {
  for (const ended of ["ended by SIGSEGV", "stopped after 600 s", "exited with code 3", "exited with code 101"]) {
    for (const [summary, none] of [[passed(1), false], [passed(0), true]]) {
      const { sequences, missing, failure } = readRun(summary, 1500, ended);
      assert.deepEqual([sequences, missing, failure.kind], [0, none, "ended without a report"], ended);
      assert.ok(failure.message.endsWith(`; ${ended}`), failure.message);
    }
  }
  const crashed = readRun(report(LOST, CLEAR, 312), 1500, "ended by SIGSEGV");
  assert.equal(crashed.sequences, 313);
  assert.equal(crashed.failure.kind, "MoveTab {…} lost […] for good, then ended by SIGSEGV");
  assert.equal(crashed.failure.input, "vec![Close(vec![44, 7], true), Clear(69)]");
  assert.equal(readRun(report(LOST, CLEAR, 312), 1500, "exited with code 101").failure.message, LOST, "a failed test always exits with 101");
});

test("a run the hunt called off is no failure, and one it had printed is kept", () => {
  assert.deepEqual(readRun("running 1 test\n", 1500, "called off"), { missing: false, sequences: 0 });
  const { sequences, failure } = readRun(report(LOST, CLEAR, 312), 1500, "called off");
  assert.equal(sequences, 313);
  assert.deepEqual([failure.kind, failure.message], ["MoveTab {…} lost […] for good", LOST]);
});

test("how a run ended comes from its exit, not from what it printed", () => {
  assert.equal(howItEnded(null), "");
  assert.equal(howItEnded({ code: 101, killed: false, signal: null }), "exited with code 101");
  assert.equal(howItEnded({ code: null, killed: false, signal: "SIGSEGV" }), "ended by SIGSEGV");
  assert.equal(howItEnded({ code: null, killed: true, signal: "SIGKILL" }), "stopped after 600 s");
  assert.equal(howItEnded({ code: "ERR_CHILD_PROCESS_STDIO_MAXBUFFER" }), "stopped because it printed too much");
});

test("the most frequent kind comes first, and its shortest input", () => {
  const failure = (kind, input) => ({ kind, message: kind, input });
  const kinds = grouped([failure("rare", "1"), failure("often", "333"), failure("often", "22")]);
  assert.deepEqual(kinds.map(({ kind, found }) => [kind, found.map(({ input }) => input)]), [["often", ["22", "333"]], ["rare", ["1"]]]);
});

const hunt = (name, { test: body, cargo = "", mode = 0o755, starts = true }, args = []) => {
  const dir = join(scratch, `${name} hunt`);
  const runs = join(dir, "runs");
  const out = join(dir, "out");
  mkdirSync(runs, { recursive: true });
  const exe = join(dir, "integration-1a2b");
  writeFileSync(exe, `#!/bin/bash\nmkdir "${runs}/$$"\necho "$1 $ARDIA_STATE_CASES $PROPTEST_DISABLE_FAILURE_PERSISTENCE \${PWD##*/}" > "${runs}/$$/asked"\n${starts ? "echo 'running 1 test'" : ""}\n${body}\n`);
  const built = [{ reason: "compiler-artifact", target: { name: "integration" }, executable: exe }, { reason: "compiler-artifact", target: { name: "ardia_state" }, executable: null }];
  writeFileSync(join(dir, "cargo"), `#!/bin/bash\n${cargo}\ncat <<'EOF'\n${built.map((item) => JSON.stringify(item)).join("\n")}\nEOF\n`);
  chmodSync(join(dir, "cargo"), 0o755);
  chmodSync(exe, mode);
  const run = spawnSync(script, ["--seconds", "0", "--jobs", "1", "--out", out, ...args], { encoding: "utf8", timeout: 60_000, env: { ...process.env, PATH: `${dir}:${process.env.PATH}` } });
  assert.ifError(run.error);
  return { ...run, asked: () => readdirSync(runs).map((pid) => readFileSync(join(runs, pid, "asked"), "utf8").trim()), failures: () => readFileSync(join(out, "failures.txt"), "utf8") };
};
const print = (text) => `cat <<'EOF'\n${text}\nEOF`;

test("a hunt groups what it finds, keeps every failure and exits 0", () => {
  const run = hunt("finds", { test: `${print(report(LOST, CLEAR, 9))}\nexit 101` }, ["--jobs", "3", "--show", "1", "--cases", "50"]);
  assert.equal(run.status, 0, run.stderr);
  assert.deepEqual(run.asked(), Array(3).fill("any_sequence_of_actions_keeps_the_state_consistent 50 1 ardia-state"));
  assert.match(run.stdout, /state-hunt: 30 sequences in 3 runs and \d+ s, 3 failures of 1 kind\n\n {4}3x MoveTab {…} lost \[…\] for good\n/);
  assert.equal(run.stdout.match(/vec!\[Close/g).length, 1, "--show 1 prints one input");
  assert.equal(run.stdout.match(/new after/g).length, 1, "a kind is new once");
  assert.equal(run.failures().match(/vec!\[Close/g).length, 3, "the file has them all");
});

test("a hunt that finds nothing says how much it tried", () => {
  const run = hunt("clean", { test: print(passed(1)) }, ["--cases", "2000"]);
  assert.equal(run.status, 0, run.stderr);
  assert.match(run.stdout, /state-hunt: 2,000 sequences in 1 run and \d+ s, 0 failures of 0 kinds\n$/);
  assert.equal(run.failures(), "");
});

test("a run ended by a signal is reported", () => {
  for (const [name, printed] of [["silent", ""], ["passed", print(passed(1))]]) {
    const run = hunt(name, { test: `${printed}\nkill -ABRT $$` });
    assert.equal(run.status, 0, run.stderr);
    assert.match(run.stdout, /1x ended without a report\n.*; ended by SIGABRT/, name);
  }
});

test("a hunt that tried nothing fails", () => {
  const unknown = hunt("unknown", { test: print(passed(0)) }, ["--test", "no_such_test"]);
  assert.equal(unknown.status, 1);
  assert.match(unknown.stderr, /state-hunt: no test is called no_such_test/);
  const aborted = hunt("unknown and aborted", { test: `${print(passed(0))}\nkill -ABRT $$` }, ["--test", "no_such_test"]);
  assert.equal(aborted.status, 1);
  assert.match(aborted.stderr, /state-hunt: no test is called no_such_test/);
  assert.match(aborted.failures(), /ended by SIGABRT/, "the crash is kept");
  const unbuilt = hunt("unbuilt", { test: "", cargo: "exit 101" });
  assert.equal(unbuilt.status, 1);
  assert.match(unbuilt.stderr, /the test didn't build/);
  assert.deepEqual(unbuilt.asked(), []);
});

test("a test program that can't start fails the hunt", () => {
  const locked = hunt("locked", { test: print(passed(1)), mode: 0o644 });
  assert.equal(locked.status, 1);
  assert.match(locked.stderr, /state-hunt: the test didn't start: .*EACCES/);
  const gone = hunt("gone", { test: print(passed(1)), cargo: 'rm "$(dirname "$0")/integration-1a2b"' });
  assert.equal(gone.status, 1);
  assert.match(gone.stderr, /state-hunt: the test didn't start: .*ENOENT/);
  for (const run of [locked, gone]) assert.doesNotMatch(run.stdout, /0 failures/);
});

test("one run that can't start stops the others at once and keeps what they found", () => {
  const body = `here="$(dirname "$0")"
if mkdir "$here/first" 2>/dev/null; then
  ${print(report(LOST, CLEAR, 9))}
  touch "$here/printed"
  exec perl -e 'sleep 30; open my $done, ">", $ARGV[0]' "$here/waited"
fi
for _ in $(seq 600); do [ ! -e "$here/printed" ] || break; sleep 0.05; done
rm -f "$0"
${print(passed(1))}`;
  const run = hunt("breaks", { test: body }, ["--seconds", "3600", "--jobs", "2"]);
  assert.equal(run.status, 1);
  assert.match(run.stderr, /the test didn't start: .*ENOENT/);
  assert.equal(run.asked().length, 2, "both ran");
  assert.ok(!existsSync(join(scratch, "breaks hunt", "waited")), "the hunt didn't wait for the run still going");
  assert.equal(run.failures(), `MoveTab {…} lost […] for good\n  ${LOST}\n  vec![Close(vec![44, 7], true), Clear(69)]\n\n`);
  assert.match(run.stdout, /state-hunt: every failure is in .*failures\.txt/);
});

test("a test program that ends before its test starts fails the hunt", () => {
  const run = hunt("unstarted", { test: "echo 'cannot open shared object file' >&2; exit 127", starts: false }, ["--seconds", "3600"]);
  assert.equal(run.status, 1);
  assert.match(run.stderr, /state-hunt: the test program ended before its test started: cannot open shared object file; exited with code 127/);
  assert.equal(run.failures(), "", "it is no failure of the test");
});

test("wrong options are refused before anything is built", () => {
  for (const [args, why] of [
    [["--seconds", "2m"], /--seconds takes a whole number from 0/],
    [["--jobs", "0"], /--jobs takes a whole number from 1/],
    [["--sceonds", "2"], /sceonds/],
  ]) {
    const run = hunt(`wrong-${args[0]}`, { test: print(passed(1)) }, args);
    assert.equal(run.status, 1);
    assert.match(run.stderr, why);
    assert.deepEqual(run.asked(), []);
  }
  const help = spawnSync(script, ["--help"], { encoding: "utf8" });
  assert.equal(help.status, 0);
  assert.match(help.stdout, /scripts\/agent\/run --ci --runner ubuntu/);
});
