import assert from "node:assert/strict";
import { test } from "node:test";
import { app, readCode, rustFns, wallClock } from "../../../scripts/lib/gpui-source.mjs";

test("release notes tests check the launch result without waiting for unrelated jobs", () => {
  const tests = readCode(`${app}/app_commands.rs`).split("mod tests {")[1];
  const launch = rustFns(tests).filter(({ body }) => /release_notes|marker/.test(body));
  assert.ok(launch.length);
  for (const { name, body } of launch) {
    assert.doesNotMatch(body, /\.(?:queued_jobs|recv_timeout)\s*\(/, `${name} must not wait for the coordinator to go idle`);
    assert.doesNotMatch(body, wallClock, `${name} must not depend on scheduler timing`);
  }
});
