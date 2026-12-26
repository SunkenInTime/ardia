import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

const patch = readFileSync(new URL("../../../engine/patches/chromium-mac-mouse-move-cursor-check.patch", import.meta.url), "utf8");
const after = patch.slice(patch.indexOf("\n--- a/")).split("\n").filter((line) => /^[ +](?!\+\+ )/.test(line)).map((line) => line.slice(1)).join("\n");
const method = after.match(/- \(BOOL\)macOSMayHaveResetCursor \{[^]+?\n\}/)[0];
const check = after.match(/    if \(\[self macOSMayHaveResetCursor\][^]+?\n    \}/)[0];

const program = (mouseMoved, method_ = method) => `
  #import <AppKit/AppKit.h>
  static int asked;
  static id shown;
  @interface Cursor : NSObject
  + (id)currentSystemCursor;
  - (void)set;
  @end
  @implementation Cursor
  + (id)currentSystemCursor { asked++; return shown; }
  - (void)set { shown = self; }
  @end
  @interface FakeWindow : NSObject
  @property NSWindowStyleMask styleMask;
  @property(strong) FakeWindow* parentWindow;
  @end
  @implementation FakeWindow
  @end
  #define NSWindow FakeWindow
  #define NSCursor Cursor
  @interface View : NSObject {
   @public
    Cursor* _currentCursor;
    BOOL _fullScreenMayHaveResetCursor;
    BOOL _lastMoveWasInFullScreen;
  }
  @property(strong) FakeWindow* window;
  @property BOOL held;
  @end
  @implementation View
  - (BOOL)shouldChangeCurrentCursor { return !self.held; }
  ${method_}
  - (void)move {
    ${mouseMoved}
  }
  @end
  int main() {
    Cursor* arrow = [Cursor new];
    for (int attached = 0; attached < 2; attached++) {
      View* view = [View new];
      FakeWindow* outer = [FakeWindow new];
      view.window = attached ? [FakeWindow new] : outer;
      if (attached) view.window.parentWindow = outer;
      view->_currentCursor = [Cursor new];
      [view->_currentCursor set];
      asked = 0;
      for (int move = 0; move < 100; move++) [view move];
      printf("%d ", asked);
      outer.styleMask = NSWindowStyleMaskFullScreen;
      int wrong = 0;
      for (int move = 0; move < 100; move++) {
        if (move % 7 == 0) shown = arrow;
        [view move];
        wrong += shown != view->_currentCursor;
      }
      shown = arrow;
      outer.styleMask = 0;
      asked = 0;
      [view move];
      wrong += shown != view->_currentCursor;
      for (int move = 0; move < 100; move++) [view move];
      printf("%d %d ", wrong, asked);
    }
    int runs = 0, stale = 0, needless = 0;
    const int length = 7;
    for (int code = 0; code < 1 << 2 * length; code++) @autoreleasepool {
      View* view = [View new];
      view.window = [FakeWindow new];
      view->_currentCursor = [Cursor new];
      [view->_currentCursor set];
      BOOL wrong = NO, full = NO;
      int allowed = 0, afterwards = 0;
      for (int step = 0, left = code; step < length; step++, left >>= 2) {
        const BOOL nowFull = left & 1;
        view.held = (left & 2) != 0;
        view.window.styleMask = nowFull ? NSWindowStyleMaskFullScreen : 0;
        if (full && !nowFull) allowed++;
        full = nowFull;
        if (full) shown = arrow;
        asked = 0;
        [view move];
        if (!full) afterwards += asked;
        wrong |= !view.held && shown != view->_currentCursor;
      }
      runs++;
      stale += wrong;
      needless += afterwards > allowed;
    }
    printf("%d %d %d", runs, stale, needless);
  }
`;

function run(source) {
  const scratch = mkdtempSync(join(tmpdir(), "ardia-mouse-cursor-"));
  try {
    const binary = join(scratch, "moves");
    execFileSync("clang", ["-fobjc-arc", "-x", "objective-c", "-", "-framework", "AppKit", "-o", binary], { input: source, timeout: 60_000 });
    return execFileSync(binary, { encoding: "utf8" }).trim().split(" ").map(Number);
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

test("moving the mouse asks the window server for the cursor only in full screen, where macOS resets it", { skip: process.platform !== "darwin" && "macOS only" }, () => {
  const [windowed, wrong, afterwards] = [0, 0, 1];
  const fixed = run(program(check));
  assert.deepEqual(fixed.slice(0, 6), [windowed, wrong, afterwards, windowed, wrong, afterwards], "calls in a window, wrong cursors in and just after full screen, calls after it; then the same for an attached window");
  assert.deepEqual(fixed.slice(6), [16384, 0, 0], "every run of seven moves in or out of full screen, with the cursor held or not: runs, runs with a wrong cursor, runs with a needless question");
  const everywhere = check.replace("macOSMayHaveResetCursor", "shouldChangeCurrentCursor");
  assert.deepEqual(run(program(everywhere)).slice(0, 3), [100, 0, 101], "Chromium asks on every move");
  assert.ok(run(program(""))[1] > 0, "without the check the arrow stays");
  const usedUp = method.replace(/  if \(!_fullScreenMayHaveResetCursor \|\| [^]+?\n  \}\n/, "  const BOOL may = _fullScreenMayHaveResetCursor && [self shouldChangeCurrentCursor];\n").replace("return YES;", "return may;");
  assert.ok(run(program(check, usedUp))[7] > 0, "a move with the cursor held must not use up the repair");
  const late = method.replace("  if (fullScreen) {", "  if (fullScreen && [self shouldChangeCurrentCursor]) {");
  assert.ok(run(program(check, late))[7] > 0, "a held cursor in full screen must still be repaired afterwards");
});
