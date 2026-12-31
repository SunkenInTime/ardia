import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

test("macOS keeps the main loop alive for WebKit store shutdown only after quit commits (#19462)", () => {
  const lifetime = read("engine/core/src/ardia/core/ac_lifetime.mm");
  const committed = lifetime.slice(lifetime.indexOf("NSApplicationWillTerminateNotification"), lifetime.indexOf("@interface ACAppControllerStandIn"));
  assert.match(committed, /g_phase = QuitPhase::kExiting;[^]*PrepareForExit\(&ReleaseAppKeepAlive\)/,
    "hand WebKit its last run-loop turns before dropping the application keep-alive");
  assert.doesNotMatch(lifetime.slice(0, lifetime.indexOf("NSApplicationWillTerminateNotification")), /PrepareForExit\(/);
  assert.doesNotMatch(committed, /\bReleaseAppKeepAlive\s*\(/,
    "the observer must wait for WebKit or the timeout before releasing the application keep-alive");
  assert.match(committed, /PostDelayedTask\([^]*ReleaseAppKeepAlive[^]*base::Seconds\(/,
    "a missing store reply cannot strand quit");
  const boot = production(read("crates/app/src/boot/macos.rs"));
  assert.match(boot, /on_prepare_for_exit\([^]*hold_for_quit\(\)[^]*page::prepare_for_exit\(/);
  const source = production(read("crates/webkit/src/page/macos/configuration.rs"));
  const prepare = functionBody(source, "prepare_for_exit");
  assert.match(prepare, /if !exit\.begin\(ready\)\s*\{\s*return;\s*\}\s*stop_main_pump\(\)/,
    "join an existing shutdown before draining pages or taking stores again");
  assert.match(prepare, /stop_main_pump\(\)[^]*close_all\(\)[^]*release_resume_hosts\(\)[^]*STORES\.take[^]*_setCompletionHandlerForRemovalFromNetworkProcess/);
  assert.match(functionBody(source, "store_for"), /pump_closed\(\)/);
});
