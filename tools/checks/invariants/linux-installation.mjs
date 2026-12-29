import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

test("only the XDG write gets extra time for MIME repairs (#18564)", () => {
  const source = production(read(`${app}/system_setup/linux.rs`));
  const ask = functionBody(source, "ask");
  assert.match(ask, /elapsed\(\)\s*>=\s*XDG_SETTINGS_WAIT/);
  assert.doesNotMatch(ask, /set_timed_out/);
  assert.match(functionBody(source, "set_default"), /set_timed_out\(start\.elapsed\(\)\)/);
});

test("Linux keeps the startup path lossless for the updater (#18112)", () => {
  const source = production(read(`${app}/control_peer/linux.rs`));
  assert.match(source, /fn own_executable\(\) -> Option<&'static (?:std::path::)?Path>/);
  assert.match(source, /OWN_EXECUTABLE: .*OnceLock<Option<(?:std::path::)?PathBuf>>/);
});

test("hosted startup saves the installation path before opening the profile (#18112)", () => {
  const start = functionBody(production(read(`${app}/hosted_desktop/mod.rs`)), "start");
  const remember = start.indexOf("platform::remember_own_executable()");
  assert.ok(remember >= 0 && remember < start.indexOf("prepare_profile("));
});

test("xdg-settings can resolve the AppImage guide's executable as a plain first word (#18112)", () => {
  const guide = read("scripts/build/linux/linux-port.md");
  assert.match(guide, /^Exec=\/[^\s"']+\.AppImage %U$/m);
});

test("both Unix platform roots expose the package launcher to program discovery", () => {
  for (const root of ["mod", "macos"]) {
    assert.match(read(`${app}/platform/${root}.rs`), /\bmod ardia_launcher;/, root);
  }
});

for (const [file, name] of [
  ["system_probe/linux_browser.rs", "installed"],
  ["system_probe/linux.rs", "resolved_executable"],
  ["plugins/programs/os/platform/unix.rs", "browser_launcher"],
  ["updater/desktop/linux.rs", "start_backend"],
]) {
  test(`${name} uses the original install path across a package swap (#18112)`, () => {
    const body = functionBody(production(read(`${app}/${file}`)), name);
    assert.match(body, /\b(?:own|remembered)_executable\(\)/);
    assert.doesNotMatch(body, /\bcurrent_exe\(/);
  });
}
