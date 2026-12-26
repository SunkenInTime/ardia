import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

const patch = readFileSync(new URL("../../../engine/patches/chromium-mac-frame-adjustment-skips-space-query.patch", import.meta.url), "utf8");
const setter = patch.split("\n").filter((line) => /^\+(?!\+\+ )/.test(line)).map((line) => line.slice(1)).join("\n");

const program = (setter) => `
  #import <AppKit/AppKit.h>
  #import <objc/runtime.h>
  static int questions;
  static BOOL (*original)(id, SEL);
  static BOOL Counted(id window, SEL selector) { questions++; return original(window, selector); }
  @interface NSWindow (Private)
  - (void)_setFrame:(NSRect)frame fromAdjustmentToScreen:(NSScreen*)screen anchorIfNeeded:(const CGPoint*)anchor animate:(BOOL)animate;
  @end
  @interface TestWindow : NSWindow
  @end
  @implementation TestWindow {
    BOOL _inSetFrameFromAdjustment;
  }
  - (void)_setFrame:(NSRect)frame fromAdjustmentToScreen:(NSScreen*)screen anchorIfNeeded:(const CGPoint*)anchor animate:(BOOL)animate {
    _inSetFrameFromAdjustment = YES;
    [super _setFrame:frame fromAdjustmentToScreen:screen anchorIfNeeded:anchor animate:animate];
    _inSetFrameFromAdjustment = NO;
  }
  ${setter}
  @end
  static int Asked(void (^work)(void)) { questions = 0; work(); return questions; }
  int main() {
    @autoreleasepool {
      [NSApplication sharedApplication];
      [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
      Method method = class_getInstanceMethod(NSWindow.class, NSSelectorFromString(@"_isInSomeVisibleSpace"));
      original = (BOOL (*)(id, SEL))method_setImplementation(method, (IMP)Counted);
      TestWindow* window = [[TestWindow alloc] initWithContentRect:NSMakeRect(40, 90, 500, 300) styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskResizable backing:NSBackingStoreBuffered defer:NO];
      window.releasedWhenClosed = NO;
      window.alphaValue = 0;
      [window orderFrontRegardless];
      const NSRect wanted = NSMakeRect(60, 120, 420, 280);
      const int adjusting = Asked(^{ [window _setFrame:wanted fromAdjustmentToScreen:window.screen anchorIfNeeded:nil animate:NO]; });
      const NSRect landed = window.frame;
      const int implicit = Asked(^{
        [NSAnimationContext beginGrouping];
        NSAnimationContext.currentContext.allowsImplicitAnimation = YES;
        [window _setFrame:NSMakeRect(80, 130, 430, 290) fromAdjustmentToScreen:window.screen anchorIfNeeded:nil animate:NO];
        [NSAnimationContext endGrouping];
      });
      const int animated = Asked(^{ [window _setFrame:NSMakeRect(100, 150, 400, 260) fromAdjustmentToScreen:window.screen anchorIfNeeded:nil animate:YES]; });
      const int outside = Asked(^{ [window setFrame:NSMakeRect(70, 140, 440, 300) display:NO animate:NO]; });
      printf("%d %d %d %d %g %g %g %g", adjusting, implicit > 0, animated > 0, outside, landed.origin.x, landed.origin.y, landed.size.width, landed.size.height);
    }
  }
`;

function run(setter) {
  const scratch = mkdtempSync(join(tmpdir(), "ardia-frame-"));
  try {
    const binary = join(scratch, "frame");
    execFileSync("clang", ["-fobjc-arc", "-x", "objective-c", "-", "-framework", "AppKit", "-o", binary], { input: program(setter), timeout: 60_000 });
    return execFileSync(binary, { encoding: "utf8", timeout: 60_000 }).trim().split(" ").map(Number);
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

test("fitting a window to a changed screen never asks the window server about Spaces, and the window lands in the same place", { skip: process.platform !== "darwin" && "macOS only" }, () => {
  const [adjusting, implicit, animated, outside, ...landed] = run(setter);
  const [asked, , , , ...before] = run("");
  assert.ok(asked > 0, "macOS asks during an adjustment");
  assert.equal(adjusting, 0, "questions during an adjustment");
  assert.deepEqual(landed, before);
  assert.equal(implicit, 1, "an adjustment that may animate implicitly keeps the path macOS picks");
  assert.equal(animated, 1, "an animated adjustment keeps the path macOS picks");
  assert.equal(run(setter.replace(" && !animate", ""))[2], 0, "without the animate check, an animated adjustment jumps");
  assert.equal(outside, 1, "a frame set outside an adjustment keeps the path macOS picks");
});
