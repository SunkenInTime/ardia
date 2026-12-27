#import <AppKit/AppKit.h>
#import <IOSurface/IOSurface.h>
#import <Metal/Metal.h>
#import <QuartzCore/QuartzCore.h>

@interface MetalView : NSView
@end

@implementation MetalView
- (CALayer *)makeBackingLayer {
  return [CAMetalLayer layer];
}
@end

static void Pump(void) {
  [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.2]];
}

static IOSurface *Surface(void) {
  return [[IOSurface alloc] initWithProperties:@{
    IOSurfacePropertyKeyWidth: @64, IOSurfacePropertyKeyHeight: @64,
    IOSurfacePropertyKeyBytesPerElement: @4, IOSurfacePropertyKeyPixelFormat: @(kCVPixelFormatType_32BGRA),
  }];
}

static id Bitmap(void) {
  CGColorSpaceRef space = CGColorSpaceCreateDeviceRGB();
  CGContextRef context = CGBitmapContextCreate(NULL, 4, 4, 8, 16, space, kCGImageAlphaPremultipliedLast);
  id image = CFBridgingRelease(CGBitmapContextCreateImage(context));
  CGContextRelease(context);
  CGColorSpaceRelease(space);
  return image;
}

static void PresentDrawable(CAMetalLayer *layer) {
  layer.device = MTLCreateSystemDefaultDevice();
  layer.drawableSize = CGSizeMake(64, 64);
  layer.presentsWithTransaction = YES;
  id<CAMetalDrawable> drawable = [layer nextDrawable];
  if (!drawable) exit(3);
  id<MTLCommandBuffer> buffer = [[layer.device newCommandQueue] commandBuffer];
  MTLRenderPassDescriptor *pass = [MTLRenderPassDescriptor renderPassDescriptor];
  pass.colorAttachments[0].texture = drawable.texture;
  pass.colorAttachments[0].loadAction = MTLLoadActionClear;
  [[buffer renderCommandEncoderWithDescriptor:pass] endEncoding];
  [buffer commit];
  [buffer waitUntilScheduled];
  [drawable present];
}

int main(int argc, char **argv) {
  @autoreleasepool {
    if (argc != 2) return 64;
    NSString *way = @(argv[1]);
    if ([way isEqualToString:@"policy"]) {
      NSApplicationActivationPolicy policy = NSApplication.sharedApplication.activationPolicy;
      puts(policy == NSApplicationActivationPolicyProhibited ? "prohibited" :
           policy == NSApplicationActivationPolicyAccessory ? "accessory" : "regular");
      return 0;
    }
    [NSApplication.sharedApplication setActivationPolicy:NSApplicationActivationPolicyProhibited];
    NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 64, 64) styleMask:NSWindowStyleMaskBorderless
                                                     backing:NSBackingStoreBuffered defer:NO];
    window.releasedWhenClosed = NO;
    MetalView *view = [[MetalView alloc] initWithFrame:NSMakeRect(0, 0, 64, 64)];
    view.wantsLayer = YES;
    window.contentView = view;
    CAMetalLayer *layer = (CAMetalLayer *)view.layer;
    Pump();
    if ([way isEqualToString:@"surface"]) {
      for (int frame = 0; frame < 2; frame++) {
        layer.contents = Surface();
        Pump();
      }
    } else if ([way isEqualToString:@"surface-off-main"]) {
      dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        [CATransaction begin];
        layer.contents = Surface();
        [CATransaction commit];
      });
    } else if ([way isEqualToString:@"drawable"]) {
      PresentDrawable(layer);
    } else if ([way isEqualToString:@"picture"]) {
      layer.contents = Bitmap();
      Pump();
      layer.contents = nil;
    } else if ([way isEqualToString:@"other-layer"]) {
      CALayer *other = [CALayer layer];
      other.delegate = (id<CALayerDelegate>)view;
      other.contents = Surface();
      [layer addSublayer:other];
      Pump();
      other.delegate = nil;
    } else {
      return 64;
    }
    Pump();
    Pump();
    printf("%ld\n", (long)window.windowNumber);
  }
  return 0;
}
