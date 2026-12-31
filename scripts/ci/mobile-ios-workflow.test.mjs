import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import { test } from "node:test";
import { workflows } from "./workflows.mjs";

const { ios, "ios-ui": ui } = workflows._mobile.jobs;
const MAIN_PUSH = "github.event_name == 'push' && github.ref == 'refs/heads/main'";
const SCRIPT_TESTS = "node --test apps/ios/scripts/*.test.mjs";
const UI_TESTS = "swift test --disable-index-store --package-path apps/ios/ArdiaUI";
const CORE_BUILD = "scripts/mobile/build-core.sh --force --sim-only --profile mobile-ci";
const SIMULATOR = [
  'timed "ArdiaMobileCore build" xcodebuild build-for-testing "${core[@]}"',
  'timed "ArdiaMobileCore tests" xcodebuild test-without-building "${core[@]}"',
  'timed "ArdiaRuntime build" xcodebuild build-for-testing "${runtime[@]}"',
  'timed "ArdiaRuntime tests" xcodebuild test-without-building',
  'timed "iPhone app build" nice -n 10 xcodebuild build -project apps/ios/Ardia.xcodeproj -scheme Ardia',
];
const stepWith = (job, text) => job?.steps.find(({ run }) => run?.includes(text));

function checkLayout(jobs) {
  const [core, screens] = [jobs.ios, jobs["ios-ui"]];
  for (const command of [SCRIPT_TESTS, UI_TESTS]) {
    assert.ok(stepWith(screens, command), `ios-ui runs ${command}`);
    assert.equal(stepWith(core, command), undefined, `${command} never holds up the simulator tests`);
  }
  const simulator = stepWith(core, SIMULATOR[0]);
  for (const command of [CORE_BUILD, ...SIMULATOR]) assert.ok(stepWith(core, command), `ios runs ${command}`);
  assert.ok(core.steps.indexOf(stepWith(core, CORE_BUILD)) < core.steps.indexOf(simulator));
  for (const job of [core, screens]) {
    assert.equal(job.if, "inputs.ios");
    assert.equal(job.needs, undefined, "both jobs start at once");
    for (const step of [job, ...job.steps]) assert.equal(step["continue-on-error"], undefined);
  }
  for (const step of [simulator, stepWith(screens, UI_TESTS)]) assert.equal(step.if, undefined);
}

test("every iOS test still runs, in two jobs that don't wait for each other", () => checkLayout({ ios, "ios-ui": ui }));

test("the old serial layout is refused", () => {
  const serial = { run: [SCRIPT_TESTS, CORE_BUILD, UI_TESTS].join("\n") };
  const steps = ios.steps.map((step) => (step.run === CORE_BUILD ? serial : step));
  assert.throws(() => checkLayout({ ios: { ...ios, steps } }), /ios-ui runs node --test/);
  assert.throws(() => checkLayout({ ios: { ...ios, steps }, "ios-ui": ui }), /never holds up the simulator tests/);
  assert.throws(() => checkLayout({ ios, "ios-ui": { ...ui, needs: "ios" } }), /both jobs start at once/);
});

test("both iOS jobs use the same Xcode", () => assert.equal(ui.env.DEVELOPER_DIR, ios.env.DEVELOPER_DIR));

test("only a missing prebuilt core sets up Rust and builds it", () => {
  const missed = "steps.prebuilt.outputs.cache-hit != 'true'";
  assert.equal(stepWith(ios, CORE_BUILD).if, missed);
  assert.equal(ios.steps.find(({ id }) => id === "rust").if, missed);
  const { key, "restore-keys": near } = ios.steps.find(({ id }) => id === "prebuilt").with;
  assert.equal(near, undefined, "an older core is never used");
  for (const input of ["steps.xcode.outputs.build", "steps.mobile-lock.outputs.hash", "'rust-toolchain.toml'", "'scripts/lib/cargo-path.sh'", "'scripts/mobile/build-core.sh'", "'Cargo.toml'", "'crates/**'", "'spec/data/tlds.ts'", "'spec/data/bangList.json'"]) assert.ok(key.includes(input), input);
  const { env } = stepWith(ios, SIMULATOR[0]);
  assert.equal(env.ARDIA_MOBILE_PREBUILT, "${{ steps.prebuilt.outputs.cache-hit == 'true' && '1' || '0' }}");
  assert.equal(env.SPM_CACHE_HIT, "${{ steps.spm.outputs.cache-hit == 'true' && '1' || '0' }}");
});

test("only main saves the iOS caches, and only the core and the package checkouts", () => {
  const saves = ios.steps.filter(({ uses }) => uses?.startsWith("actions/cache/save@"));
  assert.equal(saves.length, 2);
  for (const id of ["prebuilt", "spm"]) {
    const restore = ios.steps.find((step) => step.id === id);
    const save = saves.find((step) => step.with.key === `\${{ steps.${id}.outputs.cache-primary-key }}`);
    assert.equal(save.if, `${MAIN_PUSH} && steps.${id}.outputs.cache-hit != 'true'`);
    assert.equal(save.with.path, restore.with.path);
  }
  assert.deepEqual([...ios.steps, ...ui.steps].filter(({ uses }) => uses?.startsWith("actions/cache@")), []);
});

test("a failure in either half of the UI job fails it and prints the script log", { skip: process.platform === "win32" && "drives bash scripts" }, (t) => {
  const dir = mkdtempSync(join(tmpdir(), "mobile-ios-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  for (const tool of ["node", "swift"]) {
    writeFileSync(join(dir, tool), `#!/bin/bash\necho "${tool} ran $*"\nexit "$${tool.toUpperCase()}_EXIT"\n`);
    chmodSync(join(dir, tool), 0o755);
  }
  const { run } = stepWith(ui, UI_TESTS);
  for (const [scripts, screens, expected] of [[0, 0, 0], [3, 0, 1], [0, 4, 1], [3, 4, 1]]) {
    const { status, stdout, stderr } = spawnSync("bash", ["--norc", "-e", "-c", run], {
      encoding: "utf8",
      env: { PATH: dir + delimiter + process.env.PATH, RUNNER_TEMP: dir, NODE_EXIT: String(scripts), SWIFT_EXIT: String(screens) },
    });
    assert.equal(status, expected, stderr);
    assert.match(stdout, /^node ran --test /m);
    assert.match(stdout, /^swift ran test .*--package-path apps\/ios\/ArdiaUI$/m);
    assert.ok(stdout.includes(`iOS script tests (exit ${scripts})`) && stdout.includes(`ArdiaUI tests: exit ${screens}`));
  }
});
