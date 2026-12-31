import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

test("Windows/Linux hosted and standalone launches start the blocker early, while macOS waits for the first window", () => {
  const boot = production(read(`${app}/boot.rs`));
  const hosted = functionBody(boot, "hosted_coordinator");
  assert.equal(
    hosted.indexOf("start_blocker_before_windows("),
    -1,
    "hosted_coordinator runs before the first macOS GPUI window; only hosted_desktop starts the blocker early",
  );

  const macos = production(read(`${app}/boot/macos.rs`));
  assert.equal(
    macos.indexOf("start_blocker_before_windows("),
    -1,
    "macOS must not start the blocker synchronously before shell::install opens the first window",
  );

  const desktop = functionBody(production(read(`${app}/hosted_desktop/mod.rs`)), "boot");
  const desktopReady = desktop.indexOf("hosted_coordinator(");
  const desktopStart = desktop.indexOf("coordinator.start_blocker_before_windows()");
  const desktopOwned = desktop.indexOf("once_owned()");
  assert.ok(desktopReady >= 0 && desktopReady < desktopStart && desktopStart < desktopOwned, "hosted_desktop::boot");

  const standalone = functionBody(boot, "run_standalone");
  const standaloneReady = standalone.indexOf("engine.set_policy(");
  const standaloneStart = standalone.indexOf("coordinator.start_blocker_before_windows()");
  const standalonePlugins = standalone.indexOf("coordinator.start_plugins(");
  assert.ok(
    standaloneReady >= 0 && standaloneReady < standaloneStart && standaloneStart < standalonePlugins,
    "run_standalone",
  );
});
