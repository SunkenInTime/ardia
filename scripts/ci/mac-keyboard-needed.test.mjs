import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";
import "../lib/scratch-git.mjs";
import { PATHS, changedFunctions, needsMac } from "./mac-keyboard-needed.mjs";

const REPO = fileURLToPath(new URL("../../", import.meta.url));
const workflow = requirePackage("yaml").parse(readFileSync(join(REPO, ".github/workflows/mac-keyboard.yml"), "utf8"));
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
  const BRIDGE = "crates/ardia-engine/src/macos/bridge.mm";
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
    assert.equal(needsMac(changedFunctions("HEAD^1", "HEAD", { cwd: root })), mac, `${from} → ${to}`);
    commit(path, "");
  }
});

test("the workflow starts for exactly the files it looks at", () => {
  assert.deepEqual([...workflow.on.pull_request.paths].sort(), [...PATHS].sort());
  for (const path of PATHS) assert.ok(existsSync(join(REPO, path)), `${path} is gone`);
});

test("the Mac job needs a real answer from macOS and saves nothing", () => {
  const { test: mac } = workflow.jobs;
  assert.equal(mac["runs-on"], "macos-26");
  assert.match(mac.if, /needs\.plan\.outputs\.mac == 'true'/);
  assert.equal(String(mac.env.ARDIA_REQUIRE_KEYBOARD), "1");
  assert.ok(mac["timeout-minutes"] <= 20);
  const steps = JSON.stringify(mac.steps);
  for (const name of ["question_keeps_keyboard", "appkit_main_thread"]) assert.match(steps, new RegExp(`--test ${name}\\b`));
  assert.doesNotMatch(steps, /actions\/cache|secrets\./);
  assert.deepEqual(workflow.permissions, { contents: "read" });
});
