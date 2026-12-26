#import "ArdiaPictureInPictureInternal.h"
#import "ACPiPHost.h"
#import "ArdiaPiPZoomMath.h"

#import <objc/runtime.h>

#include <vector>

using namespace ardia_pip;

@implementation ArdiaPiPZoom (Routing)

static __weak NSWindow *gZoomGesture;
static bool gScrollHeldCommand;
static ardia_pip_zoom::PinchLock gPinchLock;
static NSTimer *gPinchStall;
static NSInteger gSeenEventWindow, gSeenRoutedTo, gSeenPinches;
static BOOL gSeenFromOtherApp, gSeenConsumed;
static BOOL gLoggedPinchOpen;
static NSInteger gLoggedPinchSteps, gLoggedPinchRoutedTo, gLoggedScrollZoomSteps;
static double gLoggedPinchMagnification;
static NSTimeInterval gLoggedWheelZoomAt;

+ (BOOL)handle:(NSEvent *)event {
  return [self handle:event fromOtherApp:NO];
}

+ (BOOL)handleFromOtherApp:(NSEvent *)event {
  return [self handle:event fromOtherApp:YES];
}

+ (BOOL)handle:(NSEvent *)event fromOtherApp:(BOOL)fromOtherApp {
  const BOOL pinch = event.type == NSEventTypeMagnify;
  const NSInteger seenBefore = gSeenPinches;
  BOOL handled = pinch ? [self routePinch:event fromOtherApp:fromOtherApp] : [self route:event];
  if (pinch) [self logPinch:event handled:handled routedTo:gSeenPinches != seenBefore ? gSeenRoutedTo : 0 fromOtherApp:fromOtherApp];
  else if (handled) [self logScrollZoom:event];
  static BOOL trace = [ACPiPLaunch.shared traced:@"pipZoom"];
  if (trace)
    NSLog(@"[pip-zoom] type %lu window %ld (%@) other app %d pointer %@ cmd %d phase %lu/%lu dy %.2f precise %d mag %.3f -> %@ %@",
          (unsigned long)event.type, (long)event.windowNumber, event.window.className, fromOtherApp, NSStringFromPoint(PointerOf(event)),
          (event.modifierFlags & NSEventModifierFlagCommand) != 0, (unsigned long)event.phase,
          (unsigned long)(event.type == NSEventTypeScrollWheel ? event.momentumPhase : 0),
          event.type == NSEventTypeScrollWheel ? event.scrollingDeltaY : 0,
          event.type == NSEventTypeScrollWheel ? event.hasPreciseScrollingDeltas : 0, pinch ? event.magnification : 0,
          handled ? @"zoomed" : @"passed", NSStringFromRect(event.window.frame));
  return handled;
}

+ (void)logPinch:(NSEvent *)event handled:(BOOL)handled routedTo:(long)routedTo fromOtherApp:(BOOL)fromOtherApp {
  const NSEventPhase phase = event.phase;
  if (phase & (NSEventPhaseBegan | NSEventPhaseMayBegin)) {
    if (gLoggedPinchOpen) NoteGesture(@"pinch unfinished steps=%ld magnification=%+.3f", (long)gLoggedPinchSteps, gLoggedPinchMagnification);
    gLoggedPinchOpen = YES;
    gLoggedPinchSteps = 0;
    gLoggedPinchMagnification = event.magnification;
    gLoggedPinchRoutedTo = routedTo;
    NSString *outcome = routedTo ? [NSString stringWithFormat:@"window %ld", routedTo] : handled ? @"held" : [self enabled] ? @"passed" : @"zoom off";
    NoteGesture(@"pinch began fromOtherApp=%d appActive=%d eventWindow=%ld monitor=%d -> %@", fromOtherApp, NSApp.isActive, (long)event.windowNumber,
                FollowsPinchesFromOtherApps(), outcome);
    return;
  }
  if (!gLoggedPinchOpen) {
    if (phase & (NSEventPhaseEnded | NSEventPhaseCancelled)) {
      NoteGesture(@"pinch %@ without a start fromOtherApp=%d appActive=%d window=%ld", (phase & NSEventPhaseCancelled) ? @"cancelled" : @"ended",
                  fromOtherApp, NSApp.isActive, routedTo);
      return;
    }
    gLoggedPinchOpen = YES;
    gLoggedPinchSteps = 0;
    gLoggedPinchMagnification = 0;
    gLoggedPinchRoutedTo = routedTo;
    NoteGesture(@"pinch seen without its start phase=%lu fromOtherApp=%d appActive=%d eventWindow=%ld monitor=%d -> %@", (unsigned long)phase,
                fromOtherApp, NSApp.isActive, (long)event.windowNumber, FollowsPinchesFromOtherApps(),
                routedTo ? [NSString stringWithFormat:@"window %ld", routedTo] : handled ? @"held" : [self enabled] ? @"passed" : @"zoom off");
  }
  gLoggedPinchSteps++;
  gLoggedPinchMagnification += event.magnification;
  if (routedTo) gLoggedPinchRoutedTo = routedTo;
  if (!(phase & (NSEventPhaseEnded | NSEventPhaseCancelled))) return;
  gLoggedPinchOpen = NO;
  NoteGesture(@"pinch %@ fromOtherApp=%d window=%ld steps=%ld magnification=%+.3f", (phase & NSEventPhaseCancelled) ? @"cancelled" : @"ended", fromOtherApp,
              gLoggedPinchRoutedTo, (long)gLoggedPinchSteps, gLoggedPinchMagnification);
}

+ (void)logScrollZoom:(NSEvent *)event {
  const NSEventPhase phase = event.phase, momentum = event.momentumPhase;
  if (phase == NSEventPhaseNone && momentum == NSEventPhaseNone) {
    if (event.timestamp - gLoggedWheelZoomAt > 1) NoteGesture(@"command-wheel zoom window=%ld appActive=%d", (long)event.windowNumber, NSApp.isActive);
    gLoggedWheelZoomAt = event.timestamp;
    return;
  }
  NSWindow *window = gZoomGesture;
  if (phase & (NSEventPhaseBegan | NSEventPhaseMayBegin)) {
    gLoggedScrollZoomSteps = 0;
    NoteGesture(@"command-scroll zoom began window=%ld appActive=%d", (long)window.windowNumber, NSApp.isActive);
    return;
  }
  gLoggedScrollZoomSteps++;
  if (phase & (NSEventPhaseEnded | NSEventPhaseCancelled))
    NoteGesture(@"command-scroll zoom ended window=%ld steps=%ld", (long)window.windowNumber, (long)gLoggedScrollZoomSteps);
}

+ (BOOL)anyZoomable {
  for (NSWindow *window in NSApp.windows)
    if ([self zooms:window]) return YES;
  return NO;
}

static long StandInCoverAt(long own, long standIn, long topmost) {
  if (!topmost) return -1;
  if (topmost == own || topmost == standIn) return 0;
  CFArrayRef above = CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenAboveWindow, (CGWindowID)own);
  if (!above) return -1;
  long cover = 0;
  for (NSDictionary *info in (__bridge NSArray *)above)
    if ([info[(__bridge id)kCGWindowNumber] longValue] == topmost) {
      cover = topmost;
      break;
    }
  CFRelease(above);
  return cover;
}

+ (std::vector<ardia_pip_zoom::Window>)zoomableWindowsAt:(NSPoint)pointer topmost:(long)topmost {
  std::vector<ardia_pip_zoom::Window> windows;
  for (NSNumber *number in [NSWindow windowNumbersWithOptions:0]) {
    NSWindow *window = [NSApp windowWithWindowNumber:number.integerValue];
    if (!window || ![self zooms:window]) continue;
    ArdiaPiPZoom *zoom = objc_getAssociatedObject(window, kZoomKey);
    const NSRect frame = window.frame, shown = zoom ? [zoom shownFrame] : frame;
    ardia_pip_zoom::Window entry{(long)window.windowNumber, (long)[zoom standInNumber], {NSMinX(frame), NSMinY(frame), NSWidth(frame), NSHeight(frame)},
                                 {NSMinX(shown), NSMinY(shown), NSWidth(shown), NSHeight(shown)}, false};
    if (entry.standIn && ardia_pip_zoom::Contains(entry.shown, {pointer.x, pointer.y}))
      entry.standInClear = StandInCoverAt(entry.number, entry.standIn, topmost) == 0;
    windows.push_back(entry);
  }
  return windows;
}

+ (NSArray<NSDictionary *> *)devWindowsAt:(NSPoint)pointer {
  NSMutableArray *list = [NSMutableArray array];
  const long topmost = [NSWindow windowNumberAtPoint:pointer belowWindowWithWindowNumber:0];
  for (const ardia_pip_zoom::Window &window : [self zoomableWindowsAt:pointer topmost:topmost])
    [list addObject:@{
      @"number" : @(window.number),
      @"standIn" : @(window.standIn),
      @"frame" : NSStringFromRect(NSMakeRect(window.frame.x, window.frame.y, window.frame.w, window.frame.h)),
      @"shown" : NSStringFromRect(NSMakeRect(window.shown.x, window.shown.y, window.shown.w, window.shown.h)),
      @"standInClear" : @(window.standInClear),
      @"coveredBy" : @(window.standIn ? StandInCoverAt(window.number, window.standIn, topmost) : 0),
    }];
  return list;
}

+ (long)topmostAt:(NSPoint)pointer {
  if (!ardia_pip_zoom::UsablePointer({pointer.x, pointer.y}) || ![self anyZoomable]) return 0;
  return [NSWindow windowNumberAtPoint:pointer belowWindowWithWindowNumber:0];
}

+ (NSWindow *)windowUnder:(NSPoint)pointer {
  const long topmost = [self topmostAt:pointer];
  if (!topmost) return nil;
  const std::vector<ardia_pip_zoom::Window> windows = [self zoomableWindowsAt:pointer topmost:topmost];
  const long number = ardia_pip_zoom::WindowUnder(windows, {pointer.x, pointer.y}, topmost);
  return number ? [NSApp windowWithWindowNumber:number] : nil;
}

+ (BOOL)route:(NSEvent *)event {
  BOOL command = (event.modifierFlags & NSEventModifierFlagCommand) != 0;
  NSEventPhase phase = event.phase, momentum = event.momentumPhase;
  BOOL wheel = phase == NSEventPhaseNone && momentum == NSEventPhaseNone;
  const BOOL fresh = wheel || (phase & (NSEventPhaseBegan | NSEventPhaseMayBegin)) != 0;
  const bool starts = ardia_pip_zoom::StartsScrollZoom(gScrollHeldCommand, fresh, command);
  if (fresh) gZoomGesture = nil;
  NSWindow *window = gZoomGesture;
  const NSPoint pointer = PointerOf(event);
  if (!ardia_pip_zoom::UsablePointer({pointer.x, pointer.y})) return window != nil;
  if (!window) {
    if (!starts) return NO;
    window = [self windowUnder:pointer];
  }
  if (!window || ![self zooms:window] || ![self enabled]) return NO;
  if (!wheel) gZoomGesture = window;
  if (momentum & (NSEventPhaseEnded | NSEventPhaseCancelled)) gZoomGesture = nil;
  double dy = event.scrollingDeltaY;
  if (dy == 0 || !std::isfinite(dy)) return YES;
  [[self forWindow:window] zoomBy:ardia_pip_zoom::ScrollFactor(dy, event.hasPreciseScrollingDeltas) at:pointer ease:!event.hasPreciseScrollingDeltas];
  return YES;
}

+ (long)pinchWindowAt:(NSPoint)pointer eventWindow:(NSWindow *)window {
  if (window && [self zooms:window]) {
    ArdiaPiPZoom *zoom = objc_getAssociatedObject(window, kZoomKey);
    const NSRect frame = window.frame, shown = zoom ? [zoom shownFrame] : frame;
    const long number = window.windowNumber;
    return ardia_pip_zoom::WindowUnder(
        {{number, (long)[zoom standInNumber], {NSMinX(frame), NSMinY(frame), NSWidth(frame), NSHeight(frame)},
          {NSMinX(shown), NSMinY(shown), NSWidth(shown), NSHeight(shown)}}},
        {pointer.x, pointer.y}, 0, number);
  }
  return (long)[self windowUnder:pointer].windowNumber;
}

+ (BOOL)routePinch:(NSEvent *)event fromOtherApp:(BOOL)fromOtherApp {
  using ardia_pip_zoom::Phase;
  const NSEventPhase phase = event.phase;
  if (phase == NSEventPhaseMayBegin) return NO;
  const Phase step = (phase & NSEventPhaseCancelled) ? Phase::Cancelled
                     : (phase & NSEventPhaseEnded) ? Phase::Ended
                     : (phase & NSEventPhaseBegan) ? Phase::Began
                     : phase == NSEventPhaseNone ? Phase::None
                                                 : Phase::Changed;
  if (![self enabled]) {
    const ardia_pip_zoom::PinchStep pending = ardia_pip_zoom::FinishPending(gPinchLock);
    gPinchLock = {};
    [self apply:pending magnification:0 at:NSZeroPoint fromOtherApp:fromOtherApp];
    [self watchForStall];
    return NO;
  }
  NSWindow *eventWindow = fromOtherApp ? nil : event.window;
  const CGEventRef backing = event.CGEvent;
  const NSPoint pointer = backing ? NSPointFromCGPoint(CGEventGetUnflippedLocation(backing))
                         : eventWindow ? [eventWindow convertPointToScreen:event.locationInWindow]
                                       : NSEvent.mouseLocation;
  const BOOL usable = ardia_pip_zoom::UsablePointer({pointer.x, pointer.y});
  ardia_pip_zoom::PinchStep next;
  if ([self edgeResizing]) {
    next = ardia_pip_zoom::HoldPinch(gPinchLock, step);
  } else {
    const BOOL looks = step == Phase::Began || (!gPinchLock.owned && !gPinchLock.elsewhere && !ardia_pip_zoom::IsTerminal(step));
    const long under = usable && looks ? [self pinchWindowAt:pointer eventWindow:eventWindow] : 0;
    NSWindow *locked = gPinchLock.window ? [NSApp windowWithWindowNumber:gPinchLock.window] : nil;
    next = ardia_pip_zoom::StepPinch(gPinchLock, step, under, locked && [self zooms:locked]);
    if (!usable) next.apply = false;
  }
  [self apply:next magnification:event.magnification at:pointer fromOtherApp:fromOtherApp];
  [self watchForStall];
  [self noteSeen:event routedTo:next.window consumed:next.consume fromOtherApp:fromOtherApp];
  return next.consume;
}

+ (void)noteSeen:(NSEvent *)event routedTo:(long)window consumed:(BOOL)consumed fromOtherApp:(BOOL)fromOtherApp {
  gSeenEventWindow = event.windowNumber;
  gSeenRoutedTo = window;
  gSeenFromOtherApp = fromOtherApp;
  gSeenConsumed = consumed;
  gSeenPinches++;
}

+ (void)apply:(ardia_pip_zoom::PinchStep)next magnification:(double)magnification at:(NSPoint)pointer fromOtherApp:(BOOL)fromOtherApp {
  if (NSWindow *finished = next.finish ? [NSApp windowWithWindowNumber:next.finish] : nil) {
    ArdiaPiPZoom *previous = [self forWindow:finished];
    if (ardia_pip_zoom::SameSession(next.finishSession, [previous pinchSession])) [previous pinchEnded];
  }
  NSWindow *window = next.window ? [NSApp windowWithWindowNumber:next.window] : nil;
  if (!window) return;
  ArdiaPiPZoom *zoom = [self forWindow:window];
  const BOOL ours = next.begin || ardia_pip_zoom::SameSession(next.session, [zoom pinchSession]);
  if (!ours) return;
  if (next.cancel) [zoom cancelStandIn];
  if (next.begin) {
    const BOOL unfocused = fromOtherApp || !window.keyWindow;
    [zoom pinchBegan];
    [zoom notePinchUnfocused:unfocused fromOtherApp:fromOtherApp];
    ardia_pip_zoom::BindSession(gPinchLock, (long)window.windowNumber, (long)[zoom pinchSession]);
  }
  if (next.apply) [zoom pinchBy:ardia_pip_zoom::MagnifyFactor(magnification) at:pointer];
  if (next.end) [zoom pinchEnded];
}

+ (void)finishPendingPinch {
  [self apply:ardia_pip_zoom::FinishPending(gPinchLock) magnification:0 at:NSZeroPoint fromOtherApp:NO];
  [self watchForStall];
}

+ (void)yieldPinchOn:(NSWindow *)window {
  ardia_pip_zoom::YieldPinch(gPinchLock, window ? (long)window.windowNumber : 0);
  [self watchForStall];
}

+ (void)dropStandInOn:(NSWindow *)window {
  if (window) {
    [(ArdiaPiPZoom *)objc_getAssociatedObject(window, kZoomKey) cancelStandIn];
  } else {
    for (NSWindow *each in NSApp.windows) [(ArdiaPiPZoom *)objc_getAssociatedObject(each, kZoomKey) cancelStandIn];
  }
  [self yieldPinchOn:window];
}

+ (void)watchForStall {
  if ((!gPinchLock.owned && !gPinchLock.elsewhere) || gPinchLock.stalled) {
    [gPinchStall invalidate];
    gPinchStall = nil;
    return;
  }
  NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:ardia_pip_zoom::kPinchStall];
  if (gPinchStall.valid) return (void)(gPinchStall.fireDate = deadline);
  gPinchStall = [[NSTimer alloc] initWithFireDate:deadline interval:0 repeats:NO block:^(NSTimer *) {
    gPinchStall = nil;
    [ArdiaPiPZoom apply:ardia_pip_zoom::StallPinch(gPinchLock) magnification:0 at:NSZeroPoint fromOtherApp:NO];
  }];
  [NSRunLoop.mainRunLoop addTimer:gPinchStall forMode:NSRunLoopCommonModes];
}

+ (NSDictionary *)devLastPinch {
  return @{
    @"eventWindow" : @(gSeenEventWindow),
    @"routedTo" : @(gSeenRoutedTo),
    @"fromOtherApp" : @(gSeenFromOtherApp),
    @"consumed" : @(gSeenConsumed),
    @"events" : @(gSeenPinches),
    @"locked" : @(gPinchLock.window),
    @"session" : @(gPinchLock.session),
    @"stalled" : @(gPinchLock.stalled),
    @"stallTimer" : @(gPinchStall.valid),
  };
}

@end
