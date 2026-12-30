import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

test("hosted and standalone launches start the blocker before waiting for plugins or opening windows", () => {
  const boot = production(read(`${app}/boot.rs`));
  for (const path of ["hosted_coordinator", "run_standalone"]) {
    const body = functionBody(boot, path);
    const start = body.indexOf("coordinator.start_blocker_before_windows()");
    const ready = body.indexOf(path === "hosted_coordinator" ? "Box::new(move ||" : "engine.set_policy(");
    assert.ok(ready >= 0 && ready < start && start < body.indexOf("coordinator.start_plugins("), path);
  }
});
