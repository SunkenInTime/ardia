#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>

#include <initializer_list>

static void Answer(id value) {
  NSData *json = [NSJSONSerialization dataWithJSONObject:value options:NSJSONWritingFragmentsAllowed error:nil];
  printf("%s\n", [[NSString alloc] initWithData:json encoding:NSUTF8StringEncoding].UTF8String);
  fflush(stdout);
}

static void Post(CGEventRef event) {
  CGEventPost(kCGHIDEventTap, event);
  CFRelease(event);
  usleep(60000);
}

static void After(double seconds, dispatch_block_t done) {
  dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(seconds * NSEC_PER_SEC)), dispatch_get_main_queue(), done);
}

static void ShowMarkerUntilInputEnds() {
  NSApplication.sharedApplication.activationPolicy = NSApplicationActivationPolicyAccessory;
  NSRect screen = NSScreen.screens.firstObject.frame;
  NSWindow *marker = [[NSWindow alloc] initWithContentRect:NSMakeRect(NSMaxX(screen) - 48, 0, 48, 48)
                                                 styleMask:NSWindowStyleMaskBorderless
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  marker.backgroundColor = NSColor.magentaColor;
  marker.level = NSScreenSaverWindowLevel;
  marker.ignoresMouseEvents = YES;
  [marker orderFrontRegardless];
  [CATransaction flush];
  After(0.1, ^{ Answer(@"shown"); });
  [NSThread detachNewThreadWithBlock:^{
    char byte;
    while (read(STDIN_FILENO, &byte, 1) > 0) {}
    dispatch_async(dispatch_get_main_queue(), ^{
      [marker orderOut:nil];
      [CATransaction flush];
      Answer(@"gone");
      After(0.05, ^{ exit(0); });
    });
  }];
  [NSApp run];
}

int main(int argc, char **argv) {
  @autoreleasepool {
    NSString *what = argc > 1 ? @(argv[1]) : @"";
    if ([what isEqual:@"marker"]) {
      ShowMarkerUntilInputEnds();
    } else if ([what isEqual:@"front"]) {
      NSRunningApplication *app = NSWorkspace.sharedWorkspace.frontmostApplication;
      Answer(@{@"pid" : @(app.processIdentifier), @"name" : app.localizedName ?: @""});
    } else if ([what isEqual:@"quit"] && argc == 3) {
      Answer(@([[NSRunningApplication runningApplicationWithProcessIdentifier:atoi(argv[2])] terminate]));
    } else if ([what isEqual:@"windows"] && argc == 3) {
      NSArray *all = CFBridgingRelease(
          CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, kCGNullWindowID));
      NSMutableArray *found = [NSMutableArray array];
      for (NSDictionary *one in all) {
        CGRect box;
        CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)one[(id)kCGWindowBounds], &box);
        int layer = [one[(id)kCGWindowLayer] intValue];
        if ([one[(id)kCGWindowOwnerPID] intValue] != atoi(argv[2]) || layer < 0 || layer >= 20 || box.size.width < 40 || box.size.height < 40) continue;
        [found addObject:@{@"id" : one[(id)kCGWindowNumber], @"x" : @(box.origin.x), @"y" : @(box.origin.y), @"width" : @(box.size.width), @"height" : @(box.size.height)}];
      }
      Answer(found);
    } else if ([what isEqual:@"press"] && argc == 3) {
      for (bool down : {true, false}) Post(CGEventCreateKeyboardEvent(nullptr, (CGKeyCode)atoi(argv[2]), down));
      Answer(@YES);
    } else if ([what isEqual:@"write"] && argc == 5) {
      CGPoint at = CGPointMake(atof(argv[2]), atof(argv[3]));
      for (CGEventType kind : {kCGEventMouseMoved, kCGEventLeftMouseDown, kCGEventLeftMouseUp}) {
        CGEventRef event = CGEventCreateMouseEvent(nullptr, kind, at, kCGMouseButtonLeft);
        CGEventSetIntegerValueField(event, kCGMouseEventClickState, 1);
        Post(event);
      }
      usleep(300000);
      NSString *text = @(argv[4]);
      for (NSUInteger index = 0; index < text.length; index++) {
        for (bool down : {true, false}) {
          UniChar letter = [text characterAtIndex:index];
          CGEventRef event = CGEventCreateKeyboardEvent(nullptr, 0, down);
          CGEventKeyboardSetUnicodeString(event, 1, &letter);
          Post(event);
        }
      }
      Answer(@(CGPreflightPostEventAccess()));
    } else {
      fprintf(stderr, "usage: marker | front | quit PID | windows PID | press KEYCODE | write X Y TEXT\n");
      return 64;
    }
  }
  return 0;
}
