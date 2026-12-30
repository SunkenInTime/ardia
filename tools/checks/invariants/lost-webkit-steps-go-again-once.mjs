import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, maskLiterals, production, read, readCode, rust, rustFns } from "../../../scripts/lib/gpui-source.mjs";

test("a Back or Forward that WebKit lost is repeated once, behind the content rules, and never past a Stop (#17912)", () => {
  const body = (file, name) => functionBody(maskLiterals(production(read(`crates/webkit/src/page/macos/${file}`))), name) ?? "";
  assert.match(body("navigation.rs", "settle_page_decision"), /WKNavigationActionPolicy::Allow\);\s*note_allowed\(/,
    "watch each step from the moment it is allowed");
  assert.match(body("gate.rs", "stop_load"), /\blost_step\b[^;]*\.stopped\(\)[^]*\breturn watch_lost_step\(/, "a Stop ends the watch and looks once more whether WebKit still says it loads");
  assert.match(body("lost_steps.rs", "look_again"), /\bfirst_load\.waiting\(\)[^]*\bif !still_loading\([^{]*\{\s*return [^;]*\.ended\(\);[^]*\bearly_stop\b[^;]*\.holding\(\)[^]*\.overdue\([^;]*\bstop_waits\)[^]*\bqueue_delegate_step\(/,
    "repeat only a step that still loads and that nobody stopped or replaced, and through the gate");
});

test("Back and Forward in a WebKit tab count from the page shown, also after a Stop on a step WebKit lost (#18172)", () => {
  const asks = /\.\s*(?:canGoBack|canGoForward|backItem|forwardItem)\s*\(|\bmsg_send!\s*\[[^\]]*\b(?:canGoBack|canGoForward|backItem|forwardItem)\b/;
  const readers = rust("crates/webkit/src").flatMap((path) => rustFns(maskLiterals(production(read(path))))
    .filter((fn) => !fn.test && asks.test(fn.body)).map((fn) => `${path.split("/").pop()}::${fn.name}`));
  assert.deepEqual([...new Set(readers)].sort(), ["gate.rs::step", "lost_steps.rs::can_go_back", "lost_steps.rs::can_go_forward"],
    "WebKit's list can point at a page that never appeared: ask page::can_go_back, page::can_go_forward or entry_beside_shown");
});

test("a swipe or a page's own step in a WebKit tab is checked against the page shown before it may go (#18430)", () => {
  const body = (file, name) => functionBody(maskLiterals(production(read(`crates/webkit/src/page/macos/${file}`))), name) ?? "";
  assert.match(body("navigation.rs", "decide_navigation"), /\bstrays_from_shown\([^]*WKNavigationActionPolicy::Cancel[^]*\bqueue_delegate_step\([^]*\bnote_history_step\(/,
    "decline a step counted from a page that never came, and go to the one beside the page shown");
  assert.match(body("gate.rs", "step"), /\.aims_at\([^]*\bgoToBackForwardListItem\(/, "Ardia's own steps are already aimed, so they pass");
});

test("the native recovery check drives the timer only after WebKit loses the page (#18396)", () => {
  const source = maskLiterals(readCode("crates/app/tests/macos_harnesses/webkit_native.rs"));
  const recovery = functionBody(source, "a_history_step_shows_its_page_after_webkit_lost_the_copy_it_kept");
  assert.match(recovery, /hold_lost_step_waits_for_test\(\)[^]*?\bstep\(&tab, &web\)[^]*?\bwait\(\d+, page::saw_lost_step_for_test\)[^]*?end_lost_step_waits_for_test\(\)[^]*?\barrives\(path, before\)/,
    "hold the start timer through the original step and release the recovery timer before waiting for the new document");
  assert.match(recovery, /\bwait\(\d+, \|\| page::document_count\(&tab\) > before\)\s*&&\s*wait\(\d+, \|\| settled_on\(path\)\)/,
    "a busy Mac can delay the commit and finish separately, so each event needs its own bounded wait");
});
