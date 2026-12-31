import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { app, functionBody, read, root, webkit, withoutComments } from "../../../scripts/lib/gpui-source.mjs";

const lab = `${app}/race_lab`;
const crate = "crates/app";
const giveUp = String.raw`(?:super::)*GIVE_UP\b`;
const sameOpen = String.raw`(?:(?!\.open\()[^;])*`;
const writeOnly = String.raw`(?<!\.read\(true\)\s*)\.write\(true\)(?!\s*\.read\(true\))`;
const fifoProcess = /\bCommand::new\(\s*"mkfifo"/g;
const fifo = /\bmkfifo\b/g;
const polledFifos = [
  new RegExp(String.raw`${writeOnly}${sameOpen}\bO_NONBLOCK\b|\bO_NONBLOCK\b${sameOpen}${writeOnly}`, "g"),
  fifoProcess,
];
const shortWaits = [
  new RegExp(String.raw`\bInstant::now\(\)\s*\+(?!\s*(?:${giveUp}|within\b))`, "g"),
  new RegExp(String.raw`\brecv_timeout\((?!\s*${giveUp})`, "g"),
  new RegExp(String.raw`(?<!\bfn )\bwait_for\(\s*&?\w+,(?!\s*${giveUp})(?![^|;]*\|_\| false\))`, "g"),
  ...polledFifos,
];
const rustIn = (folder) => readdirSync(join(root, folder), { recursive: true }).map((name) => `${folder}/${name.replaceAll("\\", "/")}`).filter((path) => path.endsWith(".rs")).sort();
const offenders = (source, patterns = shortWaits) => {
  const code = withoutComments(source);
  return patterns.flatMap((pattern) => [...code.matchAll(pattern)].map((found) => code.slice(0, found.index).split("\n").length)).sort((a, b) => a - b);
};

test("a race lab wait only gives up when the test is stuck, never because the machine is busy (#10507)", () => {
  const found = readdirSync(join(root, lab)).filter((name) => name.endsWith(".rs"))
    .flatMap((name) => offenders(read(`${lab}/${name}`)).map((line) => `${lab}/${name}:${line}`));
  assert.deepEqual(found, [], "wait with lab.settle_until, lab.settles or GIVE_UP, and hold the sync key with HeldKey");
});

test("the race lab never holds a read with a FIFO, whose EOF macOS can lose (#20080)", () => {
  const sources = readdirSync(join(root, lab)).filter((name) => name.endsWith(".rs"));
  assert.ok(sources.includes("held_key.rs"), "the held sync key moved: point this check at it");
  const found = sources.flatMap((name) => offenders(read(`${lab}/${name}`), [fifo]).map((line) => `${lab}/${name}:${line}`));
  assert.deepEqual(found, [], "hold the sync key with HeldKey, which waits on a channel");
  assert.deepEqual(offenders("\nunsafe { libc::mkfifo(name.as_ptr(), 0o600) }", [fifo]), [2]);
});

test("a held read in any app test lasts until its test lets go of it (#18550, #18676)", () => {
  const sources = rustIn(crate);
  for (const folder of ["src/race_lab", "src/import/tests", "tests/integration"]) assert.ok(sources.some((path) => path.startsWith(`${crate}/${folder}/`)), `${folder} moved: this check must still read every folder of ${crate}`);
  const held = sources.filter((path) => /\/(?:integration\/(?:sync_init\w*|held_file)|shared_folders\/guard_tests)\.rs$/.test(path));
  assert.ok(held.length >= 4, "the tests that hold a file moved: point this check at them");
  const suspects = sources.filter((path) => held.includes(path) || /O_NONBLOCK|mkfifo/.test(read(path)));
  const found = suspects.flatMap((path) => offenders(read(path), held.includes(path) ? shortWaits : polledFifos).map((line) => `${path}:${line}`));
  assert.deepEqual(found, [], "hold a read with HeldFile and let_go(), wait with pump_until or up to GIVE_UP, and make a FIFO with libc::mkfifo");
});

test("no Rust test starts a process to make a FIFO (#18743)", () => {
  const sources = rustIn("crates");
  for (const path of ["crates/mobile-store/src/outbox.rs", "crates/ui/src/window/page_overlays.rs", "crates/update-verify/tests/cli.rs"]) assert.ok(sources.includes(path), `${path} moved: this check must still read every crate`);
  const found = sources.filter((path) => read(path).includes("mkfifo")).flatMap((path) => offenders(read(path), [fifoProcess]).map((line) => `${path}:${line}`));
  assert.deepEqual(found, [], "make a FIFO with libc::mkfifo");
});

test("a sync cold start lab quits out of time at once instead of waiting out the real quit limit (#10507)", () => {
  assert.doesNotMatch(read(`${lab}/cold_init.rs`), /\.quit\(\)/, "use lab.quit_within(Duration::ZERO): the held key can't arrive during the quit, so each replay would wait all of QUIT_WAIT");
});

test("the race lab wait rule rejects short and polled waits and allows the shared limit", () => {
  assert.deepEqual(offenders('\nstd::process::Command::new(\n"mkfifo",\n)', [fifoProcess]), [2]);
  assert.deepEqual(offenders("unsafe { libc::mkfifo(name.as_ptr(), 0o600) }", [fifoProcess]), []);
  for (const bad of [
    "let deadline = Instant::now() + Duration::from_secs(5);",
    "let deadline = std::time::Instant::now() + Duration::from_secs(5);",
    "call.recv_timeout(Duration::from_secs(5))",
    "wait_for(&lab, Duration::from_secs(2), |lab| listed(lab).is_some())",
    "File::options().write(true).custom_flags(libc::O_NONBLOCK).open(fifo)",
    "File::options().custom_flags(libc::O_NONBLOCK).write(true).open(fifo)",
    "File::options().custom_flags(libc::O_NONBLOCK)\n.write(true)\n.open(fifo)",
    'std::process::Command::new("mkfifo")',
  ]) assert.deepEqual(offenders(`\n${bad}`), [2], bad);
  for (const good of [
    "let deadline = Instant::now() + GIVE_UP;",
    "let deadline = std::time::Instant::now() + super::GIVE_UP;",
    "let until = Instant::now() + within;",
    "call.recv_timeout(super::GIVE_UP)",
    "File::options().read(true).custom_flags(libc::O_NONBLOCK).open(fifo)",
    "let read_end = File::options().read(true).custom_flags(libc::O_NONBLOCK).open(fifo);\nlet write_end = File::options().write(true).open(fifo);",
    "let write_end = File::options().write(true).open(fifo);\nlet read_end = File::options().read(true).custom_flags(libc::O_NONBLOCK).open(fifo);",
    "File::options().read(true).write(true).custom_flags(libc::O_NONBLOCK).open(pressure)",
    "File::options().custom_flags(libc::O_NONBLOCK).write(true).read(true).open(pressure)",
    "both(File::options().read(true).custom_flags(libc::O_NONBLOCK).open(fifo), File::options().write(true).open(fifo))",
    "wait_for(&lab, super::GIVE_UP, |lab| listed(lab).is_some())",
    "wait_for(&lab, Duration::from_millis(300), |_| false);",
    "fn wait_for(lab: &Lab, within: Duration, done: impl Fn(&Lab) -> bool) -> bool {",
  ]) assert.deepEqual(offenders(good), [], good);
});

test("slow file tests never wait for a FIFO's EOF or join a blocked peer (#19821)", () => {
  const picker = `${app}/path_picker/slow_file_tests.rs`;
  const peers = [
    picker,
    `${lab}/cold_init.rs`,
    `${lab}/held_key.rs`,
    `${crate}/tests/integration/held_file.rs`,
    `${crate}/tests/integration/sync_init.rs`,
  ];
  const unbounded = [/\.(?:join|recv)\(\s*\)/g, /\bthread::scope\(/g];
  for (const path of peers) assert.deepEqual(offenders(read(path), unbounded), [], path);
  const slow = read(picker);
  assert.deepEqual(offenders(slow, [/\b(?:mkfifo|sleep)\(/g, /\bexecutor::block_on\b/g]), [], picker);
  assert.match(functionBody(slow, "finish"), /\btimeout\(/);
  const history = functionBody(read(`${webkit}/page_safety.rs`), "a_history_write_leaves_the_bookkeeping_lock_free_while_it_writes");
  assert.deepEqual(offenders(history, [...unbounded, /\b(?:F_SETFL|read_to_end)\b/g]), [], "keep the history reader nonblocking");
});
