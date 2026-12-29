import assert from "node:assert/strict";
import { test } from "node:test";
import { app, maskLiterals, production, read, rust, rustFns } from "../../../scripts/lib/gpui-source.mjs";

const arm = (source, name) => {
  const at = source.search(new RegExp(`ShellEffect::${name}\\s*\\{[^}]*\\}\\s*=>`));
  assert.notEqual(at, -1, `the shell handles ${name}`);
  const next = source.slice(at + 1).search(/\n {12}ShellEffect::/);
  return source.slice(at, next < 0 ? undefined : at + 1 + next);
};

test("a quit's warning and downloads questions bring Ardia to the front", () => {
  const asks = rust(app).flatMap((path) => rustFns(maskLiterals(production(read(path))))
    .filter((fn) => !fn.test && /\bquit_warning\s*\(\s*&/.test(fn.body))
    .map((fn) => [`${path.slice(app.length + 1)}::${fn.name}`, /ComeForwardToAsk/.test(fn.body)]));
  assert.deepEqual(asks.sort(), [
    ["close_warnings.rs::ask_before_quitting_in", true],
  ], "a question behind another app looks like a quit that does nothing: send ShellEffect::ComeForwardToAsk with it");
  const shell = maskLiterals(production(read(`${app}/shell/effects.rs`)));
  for (const name of ["ConfirmCloseWithDownloads", "ConfirmQuitWithDownloads"])
    assert.match(arm(shell, name), /\bself\s*\.\s*come_forward_to_ask\(/, `${name} asks during a quit, so it comes forward first`);
});

test("a later quit brings back every question the engine still waits for (#17656)", () => {
  const { body } = rustFns(maskLiterals(production(read(`${app}/coordinator/quit.rs`)))).find((fn) => fn.name === "show_open_quit_question");
  assert.match(body, /\bquitting_downloads\b/, "the engine's question about downloads");
  assert.match(body, /\basking_tab\b/, "a page's question, such as Leave site?");
  assert.match(body, /\bComeForwardToAsk\b/, "an open question comes to the front");
});

test("macOS reports a quit that is repeated while one is still asked about (#17647)", () => {
  const bridge = read("crates/engine/src/macos/bridge.mm");
  const body = (signature) => bridge.slice(bridge.indexOf(signature), bridge.indexOf("\n}\n", bridge.indexOf(signature)));
  assert.match(body("bool AskBeforeTerminating() {"), /\bInstallTerminateHook\(\);/, "the engine's terminate: returns without a word while a quit is asked about");
  assert.match(body("void TerminateReportingRepeats("), /if \(gTerminateAsks == asks\) Emit\(@\{[^}]*@"terminateRepeated"\}\);/);
  assert.match(production(read(`${app}/events_pump.rs`)), /command == "terminateRepeated" => \{\s*self\.show_open_quit_question\(\);\s*\}/);
});
