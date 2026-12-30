import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, maskLiterals, readCode } from "../../../scripts/lib/gpui-source.mjs";
import { closingBrace } from "../../../scripts/lib/rust-structure.mjs";

const source = readCode("third_party/gpui/gpui_platform/tests/attached_windows.rs");
const crossings = functionBody(source, "leaving_for_the_page_is_one_exit_per_crossing");

function checkCrossings(body) {
  const code = maskLiterals(body);
  assert.doesNotMatch(code, /SendMessageW\(\s*hwnd,\s*WM_MOUSEMOVE,\s*None,/);
  assert.match(code, /let return_to_chrome = \|\| \{\s*pointer_over\(hwnd, on_chrome, hwnd,\s*\);\s*wait_for_leave_tracking\(hwnd\);/);
  const captures = [...code.matchAll(/\bSetCapture\s*\(/g)];
  assert.equal(captures.length, 2);
  for (const capture of captures) {
    assert.match(code.slice(0, capture.index), /\breturn_to_chrome\(\);\s*inputs\.borrow_mut\(\)\.clear\(\);\s*unsafe \{\s*$/,
      "wait for chrome leave tracking before SetCapture");
  }

  const loop = /\bfor crossing in [^{]+\{/.exec(code);
  assert.ok(loop);
  const open = loop.index + loop[0].length - 1;
  const crossing = code.slice(open, closingBrace(code, open));
  assert.match(crossing, /^\{\s*inputs\.borrow_mut\(\)\.clear\(\);\s*return_to_chrome\(\);\s*assert!\(\s*moves\(inputs\) >= 1,/,
    "wait for chrome leave tracking before the re-entry assertions");
  const leave = /\bSendMessageW\(\s*hwnd,\s*WM_MOUSELEAVE,/.exec(crossing);
  assert.ok(leave);
  assert.match(crossing.slice(0, leave.index), /pointer_over\(hwnd, on_page, page,\s*\);\s*pump_until\(\s*\|\| exits\(inputs\) > 0,\s*,?\s*\);\s*unsafe \{\s*$/,
    "wait for the native exit before the synthetic leave");
}

test("Windows crossings wait for native leave tracking before checking re-entry or posting duplicate moves (#19254)", () => {
  const hover = functionBody(source, "page_hover_follows_the_pointer");
  checkCrossings(crossings);
  assert.match(hover, /wait_for_leave_tracking\(page\);[\s\S]*PostMessageW\(Some\(page\), WM_MOUSEMOVE/);
  assert.match(functionBody(source, "wait_for_leave_tracking"), /pump_until\(\s*\|\|\s*leave_tracked_for\(window\)/);
});

for (const sites of [[1, 2], [1], [2]]) {
  test("Windows crossings reject bare pointer moves before capture " + sites.join(" and "), () => {
    let site = 0;
    const mutated = crossings.replace(/return_to_chrome\(\);(?=\s*inputs\.borrow_mut\(\)\.clear\(\);)/g,
      (call) => sites.includes(++site) ? 'pointer_over(hwnd, on_chrome, hwnd, "GPUI chrome");' : call);
    assert.equal(site, 2);
    assert.throws(() => checkCrossings(mutated), /before SetCapture/);
  });
}

test("Windows crossings reject a bare pointer move before the loop's re-entry assertions", () => {
  const mutated = crossings.replace(/return_to_chrome\(\);(?=\s*assert!\()/,
    'pointer_over(hwnd, on_chrome, hwnd, "GPUI chrome");');
  assert.notEqual(mutated, crossings);
  assert.throws(() => checkCrossings(mutated), /before the re-entry assertions/);
});

test("Windows crossings reject a synthetic late leave without a native exit", () => {
  const mutated = crossings.replace(/pump_until\(\s*\|\| exits\(inputs\) > 0,[^;]+;/, "");
  assert.notEqual(mutated, crossings);
  assert.throws(() => checkCrossings(mutated), /before the synthetic leave/);
});
