import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, production, read, rust } from "../../../scripts/lib/gpui-source.mjs";

const bodyIn = (code, name, path) => functionBody(code, name) ?? assert.fail(`${path} has no function ${name}: name the one that does its work now`);
const bodyOf = (path, name) => bodyIn(production(read(`${app}/${path}`)), name, path);

test("a guard that names a missing function fails instead of passing on nothing (#17673)", () => {
  assert.throws(() => bodyIn("fn renamed() {}", "shutdown_by", "a.rs"), /a\.rs has no function shutdown_by/);
  assert.equal(bodyIn("fn stop() { now() }", "stop", "a.rs"), "{ now() }");
});

test("every part that can write to the data folder at quit counts until it has ended (#17673)", () => {
  const extras = bodyOf("coordinator/quit/extras.rs", "stop_extras_here");
  assert.match(extras, /config_theme::stop\(&mut stops\)/, "the theme's folder watcher");
  assert.match(extras, /scripts\.stop_for_quit\(&mut stops\)/, "the user script worker");
  assert.match(extras, /drop\(changes\);\s*stops\.wait_for\(suggestions\)/, "the suggestions cache");
  assert.match(extras, /stops\.ended_by\(deadline\)/, "and all are waited for until the quit's deadline");
  assert.match(bodyOf("config_theme.rs", "stop"), /\.stop_for_quit\(stops\)/);
  for (const [path, name] of [["config_theme/watching.rs", "stop_for_quit"], ["plugins/v3/manager_ops.rs", "close_by"], ["plugins/v3/manager_safe.rs", "stop_hot_reload"]]) {
    assert.doesNotMatch(bodyOf(path, name), /\.stop\(\);\s*true/, `${path}: a watcher's stop can give up on a handler that still runs, so pass its answer on`);
  }
  assert.match(bodyOf("folder_watch/stopping.rs", "stop_by"), /finished\.recv_timeout\(left\) == Ok\(true\)/, "an answer isn't enough: the watcher has to say its handler ended");
  const plugins = bodyOf("plugins/v3/manager_ops.rs", "shutdown_by");
  assert.match(plugins, /updates\.by\(deadline\) && self\.journal\.finish_by\(deadline\)/, "the journal is saved again after the last update on its way");
  assert.match(plugins, /self\.close_by\(deadline\);[\s\S]*scans\.by\(deadline\)/, "a hot reload can wait for the lifecycle lock, so its scan is waited for after close_by let go of it");
  assert.doesNotMatch(bodyOf("plugins/v3/manager_ops.rs", "close_by"), /(?:scans|updates)\.by\(/, "replacing the plugin manager waits for neither");
});

test("everything that stops at quit gets the quit's one deadline (#14049)", () => {
  const extras = bodyOf("coordinator/quit/extras.rs", "stop_extras_here");
  assert.match(extras, /self\.retire_plugins_v3_by\(deadline\)/, "plugins stop within the quit's deadline");
  assert.match(extras, /self\.stop_control_socket_by\(deadline\)/, "the control socket stops within it too");
  assert.match(bodyOf("boot.rs", "run_standalone"), /\.stop_extras_by\(quit_by\)[\s\S]*LEFT_RUNNING\.store\(true/, "also in the app without an engine host, which keeps the data folder locked too");
  assert.match(bodyOf("coordinator/launch.rs", "retire_plugins_v3_by"), /\.shutdown_by\(deadline\)/, "and don't start a limit of their own");
  for (const name of ["shutdown_by", "close_by"]) assert.doesNotMatch(bodyOf("plugins/v3/manager_ops.rs", name), /SHUTDOWN_BUDGET|Instant::now\(\)\s*\+/, "the plugin manager uses the quit's deadline and starts no limit of its own");
  assert.match(bodyOf("plugins/v3/manager_safe.rs", "stop_hot_reload"), /stops\.stop_on_a_thread\([\s\S]*\.stop\(\)/, "hot reload stops on a thread the quit waits for only until its deadline");
  assert.match(bodyOf("coordinator/control_socket.rs", "stop_control_socket_by"), /server\.stop_accepting\(\);[\s\S]*stops\.stop_on_a_thread\(/, "the control socket stops accepting even if no thread can take it down");
  const hosted = bodyOf("hosted_desktop/mod.rs", "let_go_then");
  assert.match(hosted, /coordinator\.stop_extras_by\(deadline\)/, "the last stop is bounded, because the watchdog is already off");
  assert.match(hosted, /stop\(deadline\)/, "services stop within the same deadline");
  assert.match(hosted, /if settings_ended && extras_ended && services_ended &&/, "the data folder stays locked while something may still write to it");
});

test("a quit without a free thread never stops things on the main thread (#14049)", () => {
  const bounded = bodyOf("coordinator/quit/extras.rs", "stop_extras_by");
  assert.equal(bounded.match(/stop_extras_here\(/g)?.length, 1, "stopping can wait for a disk, so it only runs on the worker");
  assert.match(bounded, /ended_by\(deadline\) \|\| self\.extras_stop\.finished_by\(deadline\)/, "but it waits for the save thread that stops the same things");
  assert.match(bounded, /stops\.stop_on_a_thread\([^;]*stop_extras_here\(deadline\)/, "and that worker is counted");
});

test("work for the extension worker is refused under the lock its stop takes (#14049)", () => {
  const lane = production(read(`${app}/plugins/v3/lane.rs`));
  assert.match(bodyIn(lane, "push", "lane.rs"), /^\s*\{?\s*let mut door = self\.door\.lock\(\);/, "a check before the lock lets a late push start the worker again after stop");
  assert.match(bodyIn(lane, "stop", "lane.rs"), /\*self\.door\.lock\(\) = Door::Stopped/);
});

test("only the bounded stop waits for plugins and watchers on the main thread (#14049)", () => {
  const callers = rust(app).filter((path) => /\.stop_extras_here\(/.test(production(read(path))));
  assert.deepEqual(callers.sort(), [`${app}/boot/shutdown.rs`, `${app}/coordinator/quit/extras.rs`], "call stop_extras_by from anywhere else");
});
