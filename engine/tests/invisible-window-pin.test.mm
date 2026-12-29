#import <AppKit/AppKit.h>
#import <objc/runtime.h>

#include <cstdio>

#include "ardia/core/ac_invisible_window.h"

namespace {

int g_failures = 0;
int g_deallocated = 0;
int g_deallocated_while_observed = 0;

void Expect(bool ok, const char* scenario) {
  if (!ok) {
    std::fprintf(stderr, "FAIL %s\n", scenario);
    ++g_failures;
  }
}

int AlphaObservers(NSWindow* window) {
  id info = (__bridge id)window.observationInfo;
  if (!info) {
    return 0;
  }
  NSString* described = [info description];
  return static_cast<int>([described componentsSeparatedByString:@"Key path: alphaValue,"].count) - 1;
}

void Drain() {
  for (int turn = 0; turn < 3; ++turn) {
    [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.05]];
  }
}

}

@interface ACProbeWindow : NSWindow
@end

@implementation ACProbeWindow

- (void)dealloc {
  ++g_deallocated;
  if (AlphaObservers(self)) {
    ++g_deallocated_while_observed;
  }
}

@end

namespace {

NSWindow* OffscreenWindow() {
  NSWindow* window = [[ACProbeWindow alloc] initWithContentRect:NSMakeRect(0, 0, 64, 64)
                                                      styleMask:NSWindowStyleMaskBorderless
                                                        backing:NSBackingStoreBuffered
                                                          defer:YES];
  window.releasedWhenClosed = NO;
  return window;
}

}

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
  }

  __weak NSWindow* closed = nil;
  @autoreleasepool {
    NSWindow* window = OffscreenWindow();
    ardiacore::MakeInvisible(window);
    Expect(window.alphaValue == 0, "a pinned window starts transparent");
    Expect(window.ignoresMouseEvents, "a pinned window ignores mouse events");
    window.alphaValue = 1;
    Expect(window.alphaValue == 0, "the pin forces alpha back to 0 while the window is open");
    ardiacore::MakeInvisible(window);
    Expect(AlphaObservers(window) == 1, "pinning twice registers one alphaValue observer");

    [window close];
    Expect(AlphaObservers(window) == 0, "closing the window unregisters the alphaValue observer");
    window.alphaValue = 1;
    Expect(window.alphaValue == 1, "a closed window is no longer pinned");

    ardiacore::MakeInvisible(window);
    Expect(AlphaObservers(window) == 1, "pinning a closed window again registers one observer");
    window.alphaValue = 1;
    Expect(window.alphaValue == 0, "the new pin forces alpha back to 0");
    [window orderBack:nil];
    [window close];
    [window close];
    Expect(AlphaObservers(window) == 0, "closing the reopened window, twice, leaves no alphaValue observer");
    closed = window;
  }
  Drain();
  Expect(closed == nil, "the closed window deallocates");

  __weak NSWindow* released = nil;
  @autoreleasepool {
    NSWindow* window = OffscreenWindow();
    ardiacore::MakeInvisible(window);
    released = window;
  }
  Drain();
  @autoreleasepool {
    NSWindow* window = released;
    Expect(window != nil, "a pinned window released without closing stays alive while it is observed");
    Expect(AlphaObservers(window) == 1, "the released window is still pinned");
    [window close];
    Expect(AlphaObservers(window) == 0, "closing the released window unregisters its observer");
  }
  Drain();
  Expect(released == nil, "the released window deallocates once it closes");

  __weak NSWindow* unpinned = nil;
  @autoreleasepool {
    NSWindow* window = OffscreenWindow();
    ardiacore::MakeInvisible(window);
    objc_removeAssociatedObjects(window);
    Expect(AlphaObservers(window) == 0, "dropping the pin while the window lives unregisters its observer");
    window.alphaValue = 1;
    Expect(window.alphaValue == 1, "a window whose pin was dropped is no longer pinned");
    unpinned = window;
  }
  Drain();
  Expect(unpinned == nil, "the unpinned window deallocates");

  Expect(g_deallocated == 3, "every pinned window deallocated");
  Expect(g_deallocated_while_observed == 0, "no pinned window deallocated with an alphaValue observer");

  if (g_failures) {
    return 1;
  }
  std::printf("invisible window pin scenarios passed\n");
  return 0;
}
