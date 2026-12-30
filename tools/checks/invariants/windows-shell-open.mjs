import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

test("Windows opens downloads through the desktop's Explorer process (#18838)", () => {
  const source = production(read(`${app}/native_ui/shell/windows.rs`));
  assert.doesNotMatch(source, /\bShellExecute(?:Ex)?[AW]\b/, "a worker thread still runs shell extensions inside Ardia");
  assert.match(functionBody(source, "open_file"), /open_file_with\(path, shell_open\)/);
  assert.match(functionBody(source, "open_file_with"), /thread_under\("open-file"[\s\S]*open_target\(/);
  const desktop = functionBody(source, "desktop_shell");
  assert.match(desktop, /CoCreateInstance\(&ShellWindows, None, CLSCTX_LOCAL_SERVER\)/);
  assert.match(desktop, /SWC_DESKTOP[\s\S]*QueryActiveShellView\([\s\S]*SVGIO_BACKGROUND[\s\S]*Application\(/);
  assert.match(functionBody(source, "shell_open"), /desktop_shell\(\)[\s\S]*\.ShellExecute\(/);
});
