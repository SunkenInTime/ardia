import { execFileSync } from "node:child_process";
import { appendFileSync, existsSync, realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";

const WHOLE = [
  ".github/workflows/mac-keyboard.yml",
  "scripts/ci/mac-keyboard-needed.mjs",
  "third_party/gpui/gpui_macos/src/window/keyboard_holder.rs",
  "third_party/gpui/gpui_macos/tests/question_keeps_keyboard.rs",
  "crates/ardia-engine/src/macos/keyboard_holder.h",
];
const KEYBOARD_LINES = [
  "third_party/gpui/gpui_macos/src/window.rs",
  "third_party/gpui/gpui_macos/Cargo.toml",
  "crates/ardia-engine/src/macos/bridge.mm",
  "crates/ardia-engine/src/macos/platform.rs",
  "crates/ardia-engine/tests/appkit_main_thread/cases.rs",
];
export const PATHS = [...WHOLE, ...KEYBOARD_LINES];
const KEYBOARD = /keyboard|makeKey|keyWindow|KeyWindow|modalWindow|orderFront|activation_is_redundant|activateIgnoringOtherApps/;
const MOVES_KEYBOARD = /keyboard_holder::\w|ardia_keyboard::\w|makeKey(?:AndOrderFront|Window)|\bactivation_is_redundant\(|_keyboard\(/;
const FUNCTION_STARTS = String.raw`^(\[|[-+] ?\(|[[:alpha:]_].*[({])|^[[:space:]]*((pub(\([^)]*\))?|async|const|unsafe|extern( "[^"]*")?)[[:space:]]+)*fn[[:space:]]`;

export function changedFunctions(from, to, { cwd, paths = PATHS } = {}) {
  return execFileSync("git", [
    "-c", `diff.default.xfuncname=${FUNCTION_STARTS}`, "diff", "--function-context", "--no-ext-diff", "--no-textconv", "--no-renames", "--no-color", from, to, "--", ...paths,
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
  const mac = needsMac(changedFunctions("HEAD^1", "HEAD"));
  console.log(mac ? "a function that handles the keyboard changed, so a Mac checks it" : "no function that handles the keyboard changed, so no Mac is taken");
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `mac=${mac}\n`);
}
