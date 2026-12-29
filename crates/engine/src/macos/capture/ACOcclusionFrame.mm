#import "ACCapture.h"
#import "bridge.h"
#import <QuartzCore/QuartzCore.h>
#import <objc/runtime.h>

static NSTimeInterval captureDelay;
static constexpr NSTimeInterval kCaptureAfterOcclusion = 0.5;
static constexpr NSTimeInterval kCaptureAfterCommit = 1;
static constexpr NSTimeInterval kReleaseAfterReturn = 4;

extern "C" void ardia_bridge_set_occlusion_preview_delay(uint32_t seconds) {
  captureDelay = seconds;
}

@interface NSWindow (ACPageVisibility)
- (BOOL)isOccluded;
@end

static BOOL PageOccluded(NSWindow *window) {
  return [window respondsToSelector:@selector(isOccluded)] && window.isOccluded;
}

static CGImageRef CreatePreview(CGImageRef image) {
  size_t width = CGImageGetWidth(image), height = CGImageGetHeight(image);
  const double scale = sqrt((640.0 * 1024) / (width * height));
  if (scale >= 1) return CGImageRetain(image);
  width = MAX(1, floor(width * scale));
  height = MAX(1, floor(height * scale));
  CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
  CGContextRef context = CGBitmapContextCreate(nullptr, width, height, 8, 0, space,
                                               kCGImageAlphaPremultipliedFirst | (CGBitmapInfo)kCGBitmapByteOrder32Little);
  CGColorSpaceRelease(space);
  if (!context) return nullptr;
  CGContextDrawImage(context, CGRectMake(0, 0, width, height), image);
  CGImageRef result = CGBitmapContextCreateImage(context);
  CGContextRelease(context);
  return result;
}

static void PreparePreview(CGImageRef picture, void (^completion)(CGImageRef)) {
  CGImageRetain(picture);
  dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
    CGImageRef preview = CreatePreview(picture);
    CGImageRelease(picture);
    if (!preview) return;
    dispatch_async(dispatch_get_main_queue(), ^{
      completion(preview);
      CGImageRelease(preview);
    });
  });
}

@interface ACOcclusionFrame : NSObject
@property(nonatomic, weak) ArdiaCoreTab *tab;
- (void)clear;
- (void)documentCommitted;
@end

@implementation ACOcclusionFrame {
  NSTimer *_timer;
  NSTimer *_refresh;
  CALayer *_preview;
  NSUInteger _requested;
  NSUInteger _settled;
}

- (void)dropPicture {
  _settled = _requested;
  [_timer invalidate];
  [_preview removeFromSuperlayer];
  _preview = nil;
}

- (void)clear {
  [self dropPicture];
  [_refresh invalidate];
}

- (void)dealloc {
  [_timer invalidate];
  [_refresh invalidate];
  [_preview removeFromSuperlayer];
}

- (BOOL)canPreview:(NSView *)view inWindow:(NSWindow *)window serial:(NSUInteger)serial {
  return serial > _settled && window && view.window == window && view.superview == _tab.view &&
         view.layer && !view.hiddenOrHasHiddenAncestor && PageOccluded(window);
}

- (void)showPreview:(CGImageRef)preview inLayer:(CALayer *)parent {
  CALayer *layer = [CALayer layer];
  layer.frame = parent.bounds;
  layer.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
  layer.contents = (__bridge id)preview;
  [CATransaction begin];
  [CATransaction setDisableActions:YES];
  [parent insertSublayer:layer atIndex:0];
  [_preview removeFromSuperlayer];
  _preview = layer;
  [CATransaction commit];
}

- (void)capture:(NSWindow *)window {
  NSView *page = _tab.view;
  if (!window || page.window != window || page.hiddenOrHasHiddenAncestor || !PageOccluded(window)) return;
  Class pageView = NSClassFromString(@"ArdiaCorePageView");
  for (NSView *widget in page.subviews) {
    if (widget.hidden || ![pageView isPageView:widget] || !widget.layer) continue;
    __weak ACOcclusionFrame *owner = self;
    __weak NSView *target = widget;
    __weak NSWindow *host = window;
    __weak CALayer *destination = widget.layer;
    NSUInteger serial = ++_requested;
    [_tab copyPicture:0.25 completion:^(CGImageRef picture) {
      if (!picture || ![owner canPreview:target inWindow:host serial:serial]) return;
      PreparePreview(picture, ^(CGImageRef preview) {
        ACOcclusionFrame *frame = owner;
        NSView *view = target;
        if (![frame canPreview:view inWindow:host serial:serial] || view.layer != destination) return;
        frame->_settled = serial;
        [frame showPreview:preview inLayer:view.layer];
      });
    }];
    return;
  }
}

- (NSTimer *)timerToCapture:(NSWindow *)window after:(NSTimeInterval)delay {
  __weak ACOcclusionFrame *owner = self;
  __weak NSWindow *host = window;
  return [NSTimer scheduledTimerWithTimeInterval:delay repeats:NO block:^(NSTimer *) {
    [owner capture:host];
  }];
}

- (void)documentCommitted {
  NSWindow *window = _tab.view.window;
  if (!PageOccluded(window)) return [self clear];
  [self dropPicture];
  if (_refresh.fireDate.timeIntervalSinceNow < kCaptureAfterCommit) [_refresh invalidate];
  _timer = [self timerToCapture:window after:kCaptureAfterCommit];
}

- (void)changed:(NSNotification *)note {
  NSWindow *window = note.object;
  if (!note.userInfo[@"WindowOcclusionCheckerMac"] || _tab.view.window != window) return;
  if (PageOccluded(window)) {
    [self clear];
    _timer = [self timerToCapture:window after:MIN(kCaptureAfterOcclusion, captureDelay)];
    _refresh = [self timerToCapture:window after:captureDelay];
    return;
  }
  _settled = _requested;
  [_timer invalidate];
  [_refresh invalidate];
  if (!_preview) return;
  __weak ACOcclusionFrame *owner = self;
  _timer = [NSTimer scheduledTimerWithTimeInterval:kReleaseAfterReturn repeats:NO block:^(NSTimer *) {
    [owner clear];
  }];
}
@end

static const char kOcclusionFrame = 0;

void ACNotePageShown(ArdiaCoreTab *tab, BOOL shown) {
  ACOcclusionFrame *frame = objc_getAssociatedObject(tab, &kOcclusionFrame);
  if (shown && !frame && captureDelay > 0) {
    frame = [ACOcclusionFrame new];
    frame.tab = tab;
    [NSNotificationCenter.defaultCenter addObserver:frame selector:@selector(changed:)
                                              name:NSWindowDidChangeOcclusionStateNotification object:nil];
  } else if (!shown) {
    [frame clear];
    frame = nil;
  }
  objc_setAssociatedObject(tab, &kOcclusionFrame, frame, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
}

void ACClearPageFrame(ArdiaCoreTab *tab) {
  [(ACOcclusionFrame *)objc_getAssociatedObject(tab, &kOcclusionFrame) clear];
}

void ACPageDocumentCommitted(ArdiaCoreTab *tab) {
  [(ACOcclusionFrame *)objc_getAssociatedObject(tab, &kOcclusionFrame) documentCommitted];
}
