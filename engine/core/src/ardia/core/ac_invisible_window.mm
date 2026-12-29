// Copyright 2026 Ardia. Apache-2.0.

#include "ardia/core/ac_invisible_window.h"

#import <AppKit/AppKit.h>
#import <objc/runtime.h>

static void* kInvisibleAlphaContext = &kInvisibleAlphaContext;

@interface ACInvisibleWindowPin : NSObject
@property(nonatomic, readonly) BOOL attached;
- (instancetype)initWithWindow:(NSWindow*)window;
- (void)detach;
@end

@implementation ACInvisibleWindowPin {
  NSWindow* __strong _window;
}

- (instancetype)initWithWindow:(NSWindow*)window {
  if ((self = [super init])) {
    _window = window;
    [window addObserver:self
             forKeyPath:@"alphaValue"
                options:0
                context:kInvisibleAlphaContext];
    [NSNotificationCenter.defaultCenter addObserver:self
                                           selector:@selector(windowWillClose:)
                                               name:NSWindowWillCloseNotification
                                             object:window];
  }
  return self;
}

- (void)dealloc {
  [self detach];
}

- (BOOL)attached {
  return _window != nil;
}

- (void)detach {
  NSWindow* window = _window;
  if (!window) {
    return;
  }
  _window = nil;
  [NSNotificationCenter.defaultCenter removeObserver:self
                                                name:NSWindowWillCloseNotification
                                              object:window];
  [window removeObserver:self forKeyPath:@"alphaValue" context:kInvisibleAlphaContext];
}

- (void)windowWillClose:(NSNotification*)notification {
  [self detach];
}

- (void)observeValueForKeyPath:(NSString*)keyPath
                      ofObject:(id)object
                        change:(NSDictionary*)change
                       context:(void*)context {
  if (context != kInvisibleAlphaContext) {
    [super observeValueForKeyPath:keyPath ofObject:object change:change context:context];
    return;
  }
  NSWindow* window = object;
  if (window.alphaValue != 0) {
    window.alphaValue = 0;
  }
}

@end

namespace ardiacore {

namespace {

const void* const kInvisiblePinKey = &kInvisiblePinKey;

}

void MakeInvisible(NSWindow* window) {
  window.alphaValue = 0;
  window.ignoresMouseEvents = YES;
  ACInvisibleWindowPin* pin = objc_getAssociatedObject(window, kInvisiblePinKey);
  if (pin.attached) {
    return;
  }
  objc_setAssociatedObject(window, kInvisiblePinKey,
                           [[ACInvisibleWindowPin alloc] initWithWindow:window],
                           OBJC_ASSOCIATION_RETAIN_NONATOMIC);
}

}
