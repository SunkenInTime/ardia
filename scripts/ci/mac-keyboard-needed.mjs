import { execFileSync, spawnSync } from "node:child_process";
import { appendFileSync, existsSync, readFileSync, realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";

const WHOLE = [
  ".github/workflows/_os-macos.yml",
  "scripts/ci/mac-keyboard-needed.mjs",
  "scripts/ci/desktop.sh",
  "third_party/gpui/gpui_macos/src/window/keyboard_holder.rs",
  "third_party/gpui/gpui_macos/tests/question_keeps_keyboard.rs",
  "crates/engine/src/macos/keyboard_holder.h",
];
const KEYBOARD_LINES = [
  "third_party/gpui/gpui_macos/src/window.rs",
  "third_party/gpui/gpui_macos/src/fast/anchored_popup.rs",
  "third_party/gpui/gpui_macos/src/window/external_drop.rs",
  "third_party/gpui/gpui_macos/Cargo.toml",
  "crates/app/src/hosted_input.rs",
  "crates/app/src/link_activation/mac/here.rs",
  "crates/app/src/link_activation/mac/mod.rs",
  "crates/app/src/link_activation/mac/order.rs",
  "crates/app/src/pip_activation/macos.rs",
  "crates/app/src/window_frames/macos/utility.rs",
  "crates/engine/src/macos/bridge.mm",
  "crates/engine/src/macos/platform.rs",
  "crates/engine/src/macos/pip/ACPiPHost.mm",
  "crates/engine/src/macos/pip/ArdiaPictureInPicture.mm",
  "crates/engine/tests/appkit_main_thread/cases.rs",
  "crates/webkit/src/page/macos/delegate.rs",
  "crates/webkit/src/page/macos/fullscreen.rs",
];
export const PATHS = [...WHOLE, ...KEYBOARD_LINES];
const KEYBOARD = /keyboard|makeKey|keyWindow|KeyWindow|modalWindow|orderFront|activation_is_redundant|activateIgnoringOtherApps/;
const MOVES_KEYBOARD = /keyboard_holder::\w|ardia_keyboard::\w|makeKey(?:AndOrderFront|Window)|\bactivation_is_redundant\(|_keyboard\(/;
const FUNCTION_STARTS = String.raw`^(\[|[-+] ?\(|[[:alpha:]_].*[({])|^[[:space:]]*((pub(\([^)]*\))?|async|const|unsafe|extern( "[^"]*")?)[[:space:]]+)*fn[[:space:]]`;

export function diffRange(event, { cwd } = {}) {
  const git = (...args) => spawnSync("git", args, {
    cwd,
    encoding: "utf8",
    env: { ...process.env, GIT_NO_LAZY_FETCH: "1" },
  });
  if (event?.pull_request) {
    const head = git("rev-parse", "--verify", "HEAD^2");
    if (head.status === 0 && head.stdout.trim() === event.pull_request.head?.sha) {
      return ["HEAD^1", "HEAD"];
    }
    const base = event.pull_request.base?.sha;
    const prHead = event.pull_request.head?.sha;
    if (base && prHead) return [`${base}...${prHead}`];
    return null;
  }
  if (event && !event.forced) {
    const before = event.before;
    if (/^[0-9a-f]{40}$/.test(before ?? "") && !/^0+$/.test(before)) {
      return [before, "HEAD"];
    }
    return null;
  }
  return null;
}

export function changedFunctions(from, to, { cwd, paths = PATHS } = {}) {
  const revArgs = to === undefined ? [from] : [from, to];
  return execFileSync("git", [
    "-c", `diff.default.xfuncname=${FUNCTION_STARTS}`, "diff", "--function-context", "--no-ext-diff", "--no-textconv", "--no-renames", "--no-color", ...revArgs, "--", ...paths,
  ], { cwd, encoding: "utf8", maxBuffer: 1 << 28 });
}

export function needsMac(diff) {
  let path = null;
  for (const line of diff.split("\n")) {
    if (line.startsWith("diff --git ")) {
      path = PATHS.find((one) => line.endsWith(` b/${one}`)) ?? null;
      if (WHOLE.includes(path)) return true;
    } else if (path && !/^(?:---|\+\+\+) /.test(line) && (/^[-+]/.test(line) ? KEYBOARD : MOVES_KEYBOARD).test(line)) return true;
  }
  return false;
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) {
  let mac = true;
  if (process.env.FULL_CI !== "true") {
    let range = ["HEAD^1", "HEAD"];
    if (process.env.GITHUB_EVENT_PATH && existsSync(process.env.GITHUB_EVENT_PATH)) {
      const event = JSON.parse(readFileSync(process.env.GITHUB_EVENT_PATH, "utf8"));
      range = diffRange(event);
    }
    mac = range ? needsMac(changedFunctions(...range)) : true;
  }
  console.log(mac ? "a function that handles the keyboard changed, so a Mac checks it" : "no function that handles the keyboard changed, so no Mac is taken");
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `mac=${mac}\n`);
}
