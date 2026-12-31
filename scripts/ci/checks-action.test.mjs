import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { STUCK } from "../lib/stuck.mjs";
import { readYaml } from "./workflows.mjs";

const CONTRACTS = "node --test .github/land/*.test.cjs .github/vouch/*.test.cjs .github/cla/*.test.cjs .github/stale/*.test.cjs .github/quota/*.test.cjs";
const BOUNDARIES = "node --test tools/checks/security/boundaries.test.mjs";
const UPDATE_VERIFIERS = "python3 -m unittest crates/import-core/tests/linux-update/test_linux_update.py crates/import-core/tests/windows-update/test_windows_update.py";
const POOLED = [
  "tools/checks/lint-patterns.sh --test",
  "node tools/checks/lint-render-reach.mjs",
  "node --test tools/checks/conventions/conventions.test.mjs",
  "scripts/ci/desktop.sh invariants",
  "python3 -m unittest engine/scripts/tests/test_patch_lifecycle_check.py",
  "python3 -IB engine/scripts/patch-lifecycle-check.py",
  "python3 -IB engine/patches/build/tests/test_patch_docs.py",
  "pnpm exec tsrs -p spec/data",
  'node --test "spec/data/*.test.ts" integrations/raycast/src/scripts.test.ts',
  'node --test "plugins/pdf-viewer/test/*.test.ts" plugins/kitchen-sink/test/sink.test.ts engine/desktop/tests/media_command_script.test.mjs',
  'node --test "apps/site/server/test/*.test.mjs"',
  'node --test "apps/videos/scripts/features/*.test.mjs"',
  '(cd apps/dashboard && node --import ./test-resolve.mjs --test "src/**/*.test.ts")',
  "(cd apps/dashboard/pipeline && python3 -m unittest test_attention test_lead_metrics)",
  "node --test crates/app/src/translate/pageTranslator.test.mjs infra/vault/test/*.test.mjs",
  "node --test plugins/cloud-vault/test/*.test.ts plugins/opencode-sidechat/test/*.test.ts plugins/zen-tiling-shell/test/*.test.ts",
  "python3 -m unittest discover -s plugins/cli/bench/harness",
  "python3 scripts/build/linux/linux_formats_test.py",
  "python3 scripts/ci/metal-inputs.test.py",
  "python3 scripts/ci/mobile-lock-hash.test.py",
  "python3 scripts/ci/plan.test.py",
  "python3 scripts/ci/test-runner.test.py",
  "python3 scripts/mobile/phonon/phonon-notices.test.py",
  "python3 crates/import-core/tests/test_check_exports.py",
  'c++ -std=c++20 -Wall -Werror engine/tests/prerender-posts.test.cc -o "$RUNNER_TEMP/prerender-posts"',
  '"$RUNNER_TEMP/prerender-posts"',
  "pnpm -r --if-present run typecheck",
  "pnpm -r --if-present run test",
];
const WINDOWS = [
  "launch check-inputs-test python3 engine/windows/check_inputs_test.py",
  "launch shared-host-tests bash -c 'cd engine/linux/tests && python3 -m unittest test_launch_switches test_extension_tab_activation'",
  "launch prebuilt-test python3 engine/windows/prebuilt_test.py",
  "launch api-v2-test python3 engine/windows/api_v2_test.py",
  "launch desktop-parity-test python3 engine/windows/desktop_parity_test.py",
  "launch check-inputs python3 engine/windows/check_inputs.py",
  "launch series-win-test python3 engine/windows/series_win_test.py",
  "launch startup-background-test python3 -m unittest discover -s engine/windows -p startup_background_test.py",
  "launch launch-switches-test python3 -m unittest discover -s engine/windows/tests -p test_launch_switches.py",
  "launch profile-path-test python3 -m unittest discover -s engine/windows/tests -p test_profile_path_normalization.py",
  "launch crash-folder-test python3 -m unittest discover -s engine/windows/tests -p test_crash_folder.py",
  "launch shell-choice-test python3 -m unittest discover -s engine/windows/tests -p test_shell_choice.py",
  "launch data-dir-start-test python3 -m unittest discover -s engine/windows/tests -p test_data_dir_start.py",
  "launch extension-shortcuts-test python3 -m unittest discover -s engine/windows/tests -p test_extension_action_shortcuts.py",
  "launch native-hosts-test python3 -m unittest discover -s engine/windows/tests -p test_native_hosts.py",
  'launch_cc profile-op-policy-cc engine/windows/tests/profile_op_policy_test.cc "$RUNNER_TEMP/profile_op_policy_test"',
  'launch_cc region-shape-cc engine/windows/tests/region_shape_test.cc "$RUNNER_TEMP/region_shape_test"',
  'launch_cc extension-view-policy-cc engine/windows/tests/extension_view_policy_test.cc "$RUNNER_TEMP/extension_view_policy_test"',
  'launch_cc page-theme-cc engine/windows/tests/page_theme_test.cc "$RUNNER_TEMP/page_theme_test"',
  'launch_cc launch-features-cc engine/windows/tests/launch_features_test.cc "$RUNNER_TEMP/launch_features_test"',
  'launch_cc start-failure-cc engine/windows/tests/start_failure_test.cc "$RUNNER_TEMP/start_failure_test"',
  'launch_cc link-sender-policy-cc engine/windows/tests/link_sender_policy_test.cc "$RUNNER_TEMP/link_sender_policy_test"',
  "launch start-settled-test python3 -m unittest discover -s engine/windows/tests -p test_start_settled.py",
  'launch_cc start-settled-cc engine/windows/tests/start_settled_test.cc "$RUNNER_TEMP/start_settled_test"',
  'launch_cc cli-control-file-policy-cc engine/windows/tests/cli_control_file_policy_test.cc "$RUNNER_TEMP/cli_control_file_policy_test"',
  "launch test-log-test python3 -m unittest discover -s engine/windows/tests -p test_test_log.py",
  "launch launch-defaults-test python3 -m unittest discover -s engine/core/tests",
];
const ORDERED = [
  ["pnpm exec tsrs -p spec/data", 'node --test "spec/data/*.test.ts" integrations/raycast/src/scripts.test.ts'],
  ["pnpm -r --if-present run typecheck", "pnpm -r --if-present run test"],
  ['c++ -std=c++20 -Wall -Werror engine/tests/prerender-posts.test.cc -o "$RUNNER_TEMP/prerender-posts"', '"$RUNNER_TEMP/prerender-posts"'],
];
const LONGEST = [
  "python3 -m unittest discover -s plugins/cli/bench/harness",
  "tools/checks/lint-patterns.sh --test",
  "python3 scripts/ci/test-runner.test.py",
];
const LANE = /^launch (\S+) (?:env CARGO_BUILD_JOBS=\d+ )?bash -ec '\n([^']*)\n'\n/gm;
const WINDOWS_BLOCK = /^if \[ "\$WINDOWS_INPUTS" = true \]; then\n([\s\S]*?)^fi\n/m;

const { steps } = readYaml("../actions/checks/action.yml").runs;
const at = (name) => steps.findIndex((step) => step.name === name);
const pool = steps[at("Repository checks")];
const lanesOf = (run) => [...run.matchAll(LANE)].map(([, name, body]) => ({ name, commands: body.split("\n") }));
const firstLane = pool.run.search(LANE);
const lastLane = pool.run.lastIndexOf("report 0\n");

function problems(run) {
  const found = lanesOf(run);
  const commands = found.flatMap((lane) => lane.commands);
  const laneOf = (command) => found.findIndex((lane) => lane.commands.includes(command));
  return [
    ...POOLED.filter((command) => commands.filter((other) => other === command).length !== 1).map((command) => `not in exactly one lane: ${command}`),
    ...ORDERED.filter(([first, then]) => laneOf(first) !== laneOf(then) || commands.indexOf(first) > commands.indexOf(then)).map(([first]) => `out of order: ${first}`),
    ...(new Set(LONGEST.map(laneOf)).size < LONGEST.length ? ["the longest checks share a lane"] : []),
    ...(new Set(found.map((lane) => lane.name)).size < found.length ? ["two lanes share a name"] : []),
  ];
}

test("every repository check runs once, in a parallel lane, after what it depends on", () => {
  assert.equal(pool.if, undefined);
  assert.deepEqual(problems(pool.run), []);
});

test("a dropped, serial or reordered check is reported", () => {
  for (const command of POOLED) {
    assert.ok(problems(pool.run.replace(`\n${command}\n`, "\ntrue\n")).includes(`not in exactly one lane: ${command}`), command);
  }
  const serial = pool.run.replace(LANE, (_, name, body) => `${body}\n`);
  assert.equal(problems(serial).filter((problem) => problem.startsWith("not in exactly one lane")).length, POOLED.length);
  const oneLane = pool.run.replace(WINDOWS_BLOCK, "").replace(/\n'\nlaunch \S+ (?:env \S+ )?bash -ec '\n/g, "\n");
  assert.ok(problems(oneLane).includes("the longest checks share a lane"));
  const [first, then] = ORDERED[0];
  assert.deepEqual(problems(pool.run.replace(`${first}\n${then}`, `${then}\n${first}`)), [`out of order: ${first}`]);
});

test("security checks and what changes shared files finish before the lanes start", () => {
  const order = ["Install dependencies", "Security boundaries", "CI contracts", "Install Rust before the repository checks build with it in parallel", "Update verifiers", "Repository checks"].map(at);
  assert.ok(order.every((index) => index >= 0));
  assert.deepEqual(order, order.toSorted((a, b) => a - b));
  const [, boundaries, contracts, rust, verifiers] = order.map((index) => steps[index]);
  assert.equal(boundaries.run, BOUNDARIES, "a lane could swap a file in the checkout while the boundary check reads it");
  assert.equal(contracts.run, CONTRACTS, "shepherd.test.cjs rewrites .github/land/flaky.json while it runs");
  assert.deepEqual(rust.run.split("\n"), ["scripts/ci/rustup.sh toolchain install --profile minimal", "scripts/ci/rustup.sh target add x86_64-unknown-linux-musl"]);
  assert.equal(verifiers.run, UPDATE_VERIFIERS, "a lane could swap the verifier's sources while it is built and tested");
  assert.equal(verifiers.env, undefined);
  for (const step of [boundaries, contracts, rust, verifiers]) assert.equal(step.if, undefined, step.name);
  assert.doesNotMatch(pool.run, /boundaries\.test|\.test\.cjs|test_(?:linux|windows)_update/);
});

test("the root and Rust inputs still choose their own steps", () => {
  assert.equal(steps[at("Root script tests")].if, "inputs.root == 'true'");
  assert.equal(steps[at("Root script tests")].run, "pnpm run test:root");
  assert.equal(steps[at("Check Rust formatting")].if, "inputs.rust == 'true'");
  assert.equal(steps[at("Workspace tests including sync vectors")].if, "inputs.rust == 'true'");
});

test("the lane that builds with Cargo leaves processors for the others", () => {
  assert.match(pool.run, /^launch test-runner env CARGO_BUILD_JOBS=4 bash -ec '$/m);
});

test("the Windows input adds every Windows engine check to the lanes, and nothing else depends on it", () => {
  assert.equal(pool.env.WINDOWS_INPUTS, "${{ inputs.windows }}");
  assert.deepEqual(pool.run.match(WINDOWS_BLOCK)[1].trimEnd().split("\n").map((line) => line.trim()).sort(), WINDOWS.toSorted());
  const launched = (windows) => {
    const script = `launch() { echo "$1"; }\nlaunch_cc() { echo "$1"; }\n${pool.run.slice(firstLane, lastLane)}`;
    const { status, stdout, stderr } = spawnSync("bash", ["--noprofile", "--norc", "-euc", script], { encoding: "utf8", timeout: STUCK, env: { PATH: process.env.PATH, RUNNER_TEMP: "/unused", WINDOWS_INPUTS: windows } });
    assert.equal(status, 0, stderr);
    return stdout.trim().split("\n").sort();
  };
  const always = lanesOf(pool.run).map(({ name }) => name);
  const windows = WINDOWS.map((line) => line.split(" ")[1]);
  assert.deepEqual(launched("false"), always.toSorted());
  assert.deepEqual(launched("true"), [...always, ...windows].sort());
  assert.equal(new Set([...always, ...windows]).size, always.length + windows.length);
});

function runLanes(t, bodies, cpus, { env = {}, prelude = "" } = {}) {
  const dir = mkdtempSync(join(tmpdir(), "checks-action-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const bin = join(dir, "bin");
  mkdirSync(bin);
  writeFileSync(join(bin, "nproc"), `#!/bin/sh\necho ${cpus}\n`);
  chmodSync(join(bin, "nproc"), 0o755);
  assert.ok(firstLane > 0 && lastLane > firstLane);
  const stubs = Object.entries(bodies).map(([name, body]) => `launch ${name} bash -ec '\n${body}\n'\n`).join("");
  const script = join(dir, "step.sh");
  writeFileSync(script, pool.run.slice(0, firstLane) + prelude + stubs + pool.run.slice(lastLane));
  const summary = join(dir, "summary.md");
  const result = spawnSync("bash", ["--noprofile", "--norc", "-eo", "pipefail", script], {
    encoding: "utf8",
    timeout: STUCK,
    env: { ...process.env, PATH: `${bin}:${process.env.PATH}`, RUNNER_TEMP: dir, GITHUB_STEP_SUMMARY: summary, ...env },
  });
  const read = (path) => (existsSync(path) ? readFileSync(path, "utf8") : "");
  return { ...result, summary: read(summary), events: read(join(dir, "events")).trim().split("\n"), child: Number(read(join(dir, "child"))) };
}

test("lanes run at the same time, but never more than the runner has processors", (t) => {
  const meet = (own, other) => `echo start >>"$RUNNER_TEMP/events"\ntouch "$RUNNER_TEMP/${own}"\nuntil [ -f "$RUNNER_TEMP/${other}" ]; do [ -d "$RUNNER_TEMP" ] || exit 1; sleep 0.05; done\necho end >>"$RUNNER_TEMP/events"`;
  const { status, stdout, stderr, summary, events } = runLanes(t, { a: meet("a", "b"), b: meet("b", "a"), c: meet("c", "d"), d: meet("d", "c") }, 2);
  assert.equal(status, 0, stdout + stderr);
  let running = 0;
  const most = Math.max(...events.map((event) => (running += event === "start" ? 1 : -1)));
  assert.equal(most, 2);
  assert.match(summary, /^\| Check \| Seconds \| Exit \|\n\| --- \| --- \| --- \|\n(?:\| [abcd] \| \d+ \| 0 \|\n){4}$/);
});

test("a failed lane shows its whole log and fails the step, while the others still finish", (t) => {
  const { status, stdout, summary } = runLanes(t, { bad: "echo first line\nfalse\necho not reached", good: "echo quiet" }, 4);
  assert.equal(status, 1);
  assert.match(stdout, /::group::FAIL bad \(exit 1, \d+s\)\nfirst line\n::endgroup::\nok {4}\d+s {2}good\n/);
  assert.doesNotMatch(stdout, /not reached|quiet/);
  assert.match(summary, /\| bad \| \d+ \| 1 \|\n\| good \| \d+ \| 0 \|/);
});

test("a killed lane fails the step", (t) => {
  const { status, stdout, summary } = runLanes(t, { lost: "echo last words\nkill -9 $PPID", good: "true" }, 4);
  assert.equal(status, 1);
  assert.match(stdout, /::group::FAIL lost \(exit 137, -s\)\nlast words\n::endgroup::/);
  assert.match(summary, /\| lost \| - \| 137 \|/);
});

test("exit codes come from the parent shell's wait, never from a file a lane can write", (t) => {
  assert.doesNotMatch(pool.run, /\.status\b|\bwait -n\b/, "wait -n could take a lane's exit code before the loop reads it");
  assert.deepEqual(pool.run.match(/\bwait\b.*/g), ['wait "${pids[$i]}" || rc=$?', 'wait "$lane" || rc=$?']);
  assert.match(pool.run, /^ {2}for i in "\$\{!pids\[@\]\}"; do\n {4}name=\$\{names\[\$i\]\}\n {4}rc=0\n {4}wait "\$\{pids\[\$i\]\}" \|\| rc=\$\?\n/m);
  assert.equal(pool.run.match(/ >"\$logs\/\$name\.log" 2>&1 &\n {4}set \+m\n {4}finish_lane "\$name" "\$!"\n {2}\) &\n {2}pids\+=\("\$!"\)$/gm).length, 2);

  const folder = '"$RUNNER_TEMP/repository-checks"';
  const forge = `for end in status elapsed exit; do echo 0 >${folder}/bad.$end; done`;
  const { status, stdout, summary } = runLanes(t, {
    bad: `${forge}\nexit 3`,
    forger: `until [ -s ${folder}/bad.status ] && [ -s ${folder}/bad.elapsed ]; do [ -d "$RUNNER_TEMP" ] || exit 1; sleep 0.05; done\n${forge}`,
  }, 4);
  assert.equal(status, 1);
  assert.match(stdout, /::group::FAIL bad \(exit 3, /);
  assert.match(summary, /\| bad \| \S+ \| 3 \|\n\| forger \| \d+ \| 0 \|/);
});

test("text a lane leaves as its time is never printed", (t) => {
  const { status, stdout, summary } = runLanes(t, { odd: 'echo "::error::forged" >"$RUNNER_TEMP/repository-checks/odd.elapsed"\nkill -9 $PPID' }, 4);
  assert.equal(status, 1);
  assert.doesNotMatch(stdout + summary, /forged/);
});

test("every exit code survives until it is read, however early its lane ended", (t) => {
  const codes = Array.from({ length: 24 }, (_, index) => (index % 5 === 0 ? 0 : index + 10));
  const { status, summary } = runLanes(t, Object.fromEntries(codes.map((code, index) => [`lane-${index}`, `exit ${code}`])), 6);
  assert.equal(status, 1);
  assert.deepEqual([...summary.matchAll(/^\| lane-\d+ \| \d+ \| (\d+) \|$/gm)].map(([, code]) => Number(code)), codes);
});

const gone = (pid) => {
  assert.ok(pid > 1);
  assert.throws(() => process.kill(pid, 0), { code: "ESRCH" });
};

test("a hung lane is stopped with its children, and its log and every other failed lane's are shown", (t) => {
  const { status, stdout, summary, child } = runLanes(t, {
    hung: 'echo hung here\nsleep 900 &\necho $! >"$RUNNER_TEMP/child"\nwait',
    bad: "echo bad here\nexit 3",
    after: "echo quiet",
  }, 2, { env: { CHECKS_LANE_TIMEOUT: "2" } });
  assert.equal(status, 1);
  assert.match(stdout, /::group::FAIL hung \(exit 124, \d+s\)\nhung here\n(?:.*\n)*?hung was stopped after 2s\n::endgroup::\n/);
  assert.match(stdout, /::group::FAIL bad \(exit 3, \d+s\)\nbad here\n::endgroup::\nok {4}\d+s {2}after\n/);
  assert.match(summary, /\| hung \| \d+ \| 124 \|\n\| bad \| \d+ \| 3 \|\n\| after \| \d+ \| 0 \|/);
  gone(child);
});

const AFTER_READY = 'sleep() { until [ -s "$RUNNER_TEMP/child" ]; do [ -d "$RUNNER_TEMP" ] || exit 1; command sleep 0.05; done; SECONDS=$((SECONDS + 1000)); }\n';

test("a lane that ignores the request to stop is killed", (t) => {
  const { status, stdout, child } = runLanes(t, { stubborn: 'trap "" TERM\necho $$ >"$RUNNER_TEMP/child"\nwhile true; do read -r _ < /dev/zero; done' }, 2, { prelude: AFTER_READY });
  assert.equal(status, 1);
  assert.match(stdout, /::group::FAIL stubborn \(exit 124, /);
  gone(child);
});

test("the processor cap is never lifted: with no free slot the step fails and still reports", (t) => {
  const { status, stdout, summary } = runLanes(t, { started: 'echo $$ >"$RUNNER_TEMP/child"' }, 2, {
    prelude: `launch first bash -ec '\necho $$ >"$RUNNER_TEMP/child"\nexit 3\n'\n${AFTER_READY}jobs() { echo 1; echo 2; }\n`,
  });
  assert.equal(status, 1);
  assert.match(stdout, /^::error::No lane ended in time, so started and the lanes after it did not start\n::group::FAIL first \(exit 3, \d+s\)\n::endgroup::\n$/);
  assert.doesNotMatch(summary, /started/);
});

test("every launcher waits for a slot before it starts a lane", () => {
  assert.equal(pool.run.match(/^ {2}take_slot \|\| give_up "\$name"\n {2}names\+=\("\$name"\)$/gm).length, 2);
  assert.match(pool.run, /^lane_timeout=\$\{CHECKS_LANE_TIMEOUT:-600\}$/m);
});
