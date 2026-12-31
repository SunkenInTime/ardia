import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, read, wallClock, withoutComments } from "../../../scripts/lib/gpui-source.mjs";

test("the profile reporter and its wakeup test share a clock the test can advance (#19576)", () => {
  const source = withoutComments(read("crates/profile/src/lib.rs"));
  for (const name of ["report_loop_wakeups_and_delayed_consent", "run_report_loop_with_wait"]) {
    const body = functionBody(source, name);
    assert.ok(body, `missing ${name}`);
    assert.doesNotMatch(body, wallClock, `${name} must use the profile clock so a busy runner cannot move the deadline`);
  }
});
