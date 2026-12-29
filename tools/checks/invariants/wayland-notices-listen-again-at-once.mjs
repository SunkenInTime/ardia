import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

test("the app listens for the next Wayland page notice before it returns to the engine (#17315)", () => {
  const host = production(read("crates/app-host/src/host_loop.rs"));
  const notice = functionBody(host, "native_notice") ?? "";
  assert.match(notice, /NOTICE_WATCH_DUE\.set\(true\);\s*table\.watch_for_due_notices\(\);/, "listen again inside the notice: a pointer lock that waits for a later task is requested before the page is ready");
  assert.doesNotMatch(notice, /post_task\([^;]*(?:watch_for_due_notices|ask_for_native_notice)/, "a task runs too late for the pointer lock that follows this notice");
  const notices = production(read("crates/app-host/src/native_notices.rs"));
  assert.match(functionBody(notices, "take") ?? "", /!matches!\(notice, NativeViewNotice::PointerLock\(\.\.\)\)\s*&& \(/, "only a pointer lock never waits behind held notices");
  const patch = read("engine/patches/chromium-linux-wayland-hosted-pointer-lock.patch");
  const told = patch.indexOf("+      g_ardia_wayland_hosted_pointer_lock(surface->surface(), true);");
  const asked = patch.indexOf("+  locked_pointer_.reset(zwp_pointer_constraints_v1_lock_pointer(");
  assert.ok(told >= 0 && asked >= 0, "the engine's notice or its lock request moved: update this check");
  assert.ok(told < asked, "the engine tells the app before it asks the compositor");
});
