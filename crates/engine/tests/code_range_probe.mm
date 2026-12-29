#import <Foundation/Foundation.h>

@interface ArdiaProbeWindow : NSObject
@end

@implementation ArdiaProbeWindow
@end

extern "C" __attribute__((noinline, disable_tail_calls)) bool ArdiaProbeCallsBack(bool (*callback)(void)) {
  const bool seen = callback();
  return seen;
}
