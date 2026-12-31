import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";
import "../lib/scratch-git.mjs";
import { PATHS, changedFunctions, diffRange, needsMac } from "./mac-keyboard-needed.mjs";

const REPO = fileURLToPath(new URL("../../", import.meta.url));
const { parse } = requirePackage("yaml");
const ciWorkflow = parse(readFileSync(join(REPO, ".github/workflows/ci.yml"), "utf8"));
const macWorkflow = parse(readFileSync(join(REPO, ".github/workflows/_os-macos.yml"), "utf8"));
const maintenanceWorkflow = parse(readFileSync(join(REPO, ".github/workflows/maintenance.yml"), "utf8"));
const require = createRequire(import.meta.url);
const gate = require(join(REPO, ".github/land/gate.cjs"));

const diff = (path, ...lines) => [`diff --git a/${path} b/${path}`, "index 1..2 100644", `--- a/${path}`, `+++ b/${path}`, ...lines].join("\n");
const WINDOW = "third_party/gpui/gpui_macos/src/window.rs";

test("only a change to keyboard or activation code takes one of GitHub's five Macs", () => {
  for (const line of ["+    window.makeKeyAndOrderFront(None);", "-    keyboard_holder::show_in_front_with_keyboard(window);"])
    assert.equal(needsMac(diff(WINDOW, line)), true, line);
  for (const line of ["+    let shadow = 4.;", "@@ -12,0 +13 @@ fn set_title(&self) {", " let mask = NSWindow::keyboard_mask();"])
    assert.equal(needsMac(diff(WINDOW, line)), false, line);
  assert.equal(needsMac(diff("third_party/gpui/gpui_macos/src/window/keyboard_holder.rs", "+use objc2::rc::Retained;")), true, "the holder itself always counts");
  assert.equal(needsMac(diff("some/other/file.rs", "+keyboard")), false, "other files never do");
  assert.equal(needsMac([diff(WINDOW, "+    let a = 1;"), diff("some/other/file.md", "+makeKeyWindow")].join("\n")), false, "a line belongs to its own file");
});

test("any change inside a function that moves the keyboard counts, and one beside it doesn't", (t) => {
  const root = mkdtempSync(join(tmpdir(), "mac-keyboard-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const git = (...args) => assert.equal(spawnSync("git", ["-C", root, "-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", ...args]).status, 0, args.join(" "));
  const commit = (path, text) => {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), text);
    git("add", "-A");
    git("commit", "-qm", "change");
  };
  const BRIDGE = "crates/engine/src/macos/bridge.mm";
  const rust = `impl PlatformWindow for MacWindow {
    fn set_title(&self) {
        let long = 1;
    }

    fn activate(&self) {
        let blocked = asks(window);
        if !blocked {
            return;
        }
        let one = 1;
        let two = 2;
        let three = 3;
        let four = 4;
        keyboard_holder::show_in_front_with_keyboard(window);
    }

    fn set_shadow(&self) {
        let deep = 1;
    }
}

fn activation_is_redundant(app_active: bool, visible: bool) -> bool {
    app_active && visible
}
`;
  const objc = "- (void)hide {\n  int gone = 1;\n}\n\nvoid Show(NSWindow *window) {\n  if (!window) return;\n  int a = 1;\n  int b = 1;\n  int c = 1;\n  int d = 1;\n  ardia_keyboard::ShowInFront(window);\n}\n";
  git("init", "-q");
  commit("README", "first");
  for (const [path, text, from, to, mac] of [
    [WINDOW, rust, "if !blocked", "if blocked", true],
    [WINDOW, rust, "app_active && visible", "app_active || visible", true],
    [WINDOW, rust, "let long = 1", "let long = 2", false],
    [WINDOW, rust, "let deep = 1", "let deep = 2", false],
    [BRIDGE, objc, "if (!window)", "if (window)", true],
    [BRIDGE, objc, "int gone = 1", "int gone = 2", false],
  ]) {
    commit(path, text);
    assert.notEqual(text.replace(from, to), text, from);
    commit(path, text.replace(from, to));
    assert.equal(needsMac(changedFunctions("HEAD^1", "HEAD", { cwd: root })), mac, `${from} -> ${to}`);
    commit(path, "");
  }
});

test("diffRange resolves PR merge commits, three-dot PR fallbacks, push ranges, and fails open on forced pushes", () => {
  assert.deepEqual(
    diffRange({ pull_request: { base: { sha: "a".repeat(40) }, head: { sha: "b".repeat(40) } } }),
    [`${"a".repeat(40)}...${"b".repeat(40)}`],
  );
  assert.deepEqual(diffRange({ before: "b".repeat(40) }, { base: "c".repeat(40) }), ["c".repeat(40), "HEAD"]);
  assert.equal(diffRange({ before: "c".repeat(40) }, { base: "" }), null);
  assert.equal(diffRange({}, { base: "0".repeat(40) }), null);
  assert.equal(diffRange({ forced: true }, { base: "c".repeat(40) }), null);
});

test("every listed keyboard path exists and every keyboard_holder caller is tracked", () => {
  assert.ok(PATHS.length > 0);
  for (const path of PATHS) assert.ok(existsSync(join(REPO, path)), `${path} is gone`);
  const found = spawnSync("git", ["-C", REPO, "grep", "-lE", "keyboard_holder::|ardia_keyboard::|\\b(give_keyboard|show_in_front_with_keyboard)\\(", "--", "crates/", "third_party/gpui/"], { encoding: "utf8" });
  assert.equal(found.status, 0, found.stderr);
  const callers = found.stdout.trim().split("\n").filter((file) => file && !/(?:^|\/)tests?\//.test(file));
  assert.ok(callers.length > 0);
  for (const caller of callers) assert.ok(PATHS.includes(caller), `${caller} transfers the keyboard but is missing from PATHS`);
});

test("macos / test in CI mode is decided on Ubuntu before taking a macos-26 runner", () => {
  const gateJob = ciWorkflow.jobs.gate;
  assert.equal(gateJob["runs-on"], "ubuntu-24.04");
  const gateSteps = gateJob.steps.map((step) => step.run ?? "").join("\n");
  assert.match(gateSteps, /node scripts\/ci\/mac-keyboard-needed\.mjs/);
  assert.match(gateSteps, /node scripts\/ci\/select-root-tests\.mjs --plan-mac/);
  assert.match(gateJob.outputs.mac_keyboard, /full-ci/);
  assert.match(gateJob.outputs.mac_scripts, /full-ci/);
  assert.equal(ciWorkflow.jobs.macos.with.mac_keyboard, "${{ needs.gate.outputs.mac_keyboard == 'true' }}");
  assert.equal(ciWorkflow.jobs.macos.with.mac_scripts, "${{ needs.gate.outputs.mac_scripts == 'true' }}");

  const macTest = macWorkflow.jobs.test;
  assert.equal(macTest["runs-on"], "${{ matrix.cpu == 'x64' && 'blacksmith-6vcpu-macos-27' || 'macos-26' }}");
  assert.match(macTest.strategy.matrix.cpu, /\["arm64", "x64"\].*\|\| '\["arm64"\]'/);
  assert.match(macTest.if, /inputs\.mode == 'ci' && inputs\.mac_keyboard\)/);
  assert.doesNotMatch(macTest.if, /mac_scripts/);
  assert.match(macTest.if, /inputs\.mode == 'release' && needs\.sign\.result == 'success'/);
  const keyboardStep = macTest.steps.find((step) => step.env?.ARDIA_REQUIRE_KEYBOARD === "1");
  assert.equal(macWorkflow.jobs.scripts.if, "inputs.mode == 'ci' && inputs.mac_scripts");
  assert.equal(keyboardStep.if, "inputs.mode == 'ci' && inputs.mac_keyboard");
  assert.ok(maintenanceWorkflow.jobs["warm-appkit-cache"], "daily AppKit cache warm job exists in maintenance.yml");
  assert.equal(maintenanceWorkflow.jobs["warm-appkit-cache"]["runs-on"], "macos-26");
});

test("Land gate passes when CI skips macos / test (arm64)", () => {
  const head = "a".repeat(40);
  const verdict = gate.evaluate({
    number: 19843,
    state: "OPEN",
    isDraft: false,
    head,
    labels: ["vouch:trusted", "land"],
    labelsComplete: true,
    complete: true,
    suitesComplete: true,
    issue: { state: "linked", numbers: [19843] },
    visual: { state: "unneeded" },
    uiSurface: { state: "unneeded" },
    coderabbit: gate.coderabbitFacts({ reviewThreads: { totalCount: 0, nodes: [] } }),
    suites: [
      { id: 1, status: "COMPLETED", conclusion: "SUCCESS", app: "github-actions", workflow: "CI", event: "pull_request", runId: 100, hasRun: true },
    ],
    contexts: [
      { kind: "check", id: 10, suiteId: 1, app: "github-actions", workflow: "CI", event: "pull_request", runId: 100, name: "gate", status: "COMPLETED", conclusion: "SUCCESS", title: "" },
      { kind: "check", id: 11, suiteId: 1, app: "github-actions", workflow: "CI", event: "pull_request", runId: 100, name: "checks", status: "COMPLETED", conclusion: "SUCCESS", title: "" },
      { kind: "check", id: 12, suiteId: 1, app: "github-actions", workflow: "CI", event: "pull_request", runId: 100, name: "macos / build (arm64)", status: "COMPLETED", conclusion: "SUCCESS", title: "" },
      { kind: "check", id: 13, suiteId: 1, app: "github-actions", workflow: "CI", event: "pull_request", runId: 100, name: "macos / test (arm64)", status: "COMPLETED", conclusion: "SKIPPED", title: "" },
      { kind: "check", id: 14, suiteId: 2, app: "coderabbitai", workflow: "", event: "", runId: 0, name: "CodeRabbit", status: "COMPLETED", conclusion: "SUCCESS", title: "Review completed" },
    ],
  });
  assert.equal(verdict.state, "success", JSON.stringify(verdict));
});
