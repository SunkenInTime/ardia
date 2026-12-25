#import "link_event.h"

#import <Carbon/Carbon.h>

#include <cstdio>

namespace {

NSAppleEventDescriptor *Link(NSAppleEventDescriptor *forward, bool awaited) {
  NSAppleEventDescriptor *event = [NSAppleEventDescriptor appleEventWithEventClass:kInternetEventClass
                                                                           eventID:kAEGetURL
                                                                  targetDescriptor:NSAppleEventDescriptor.currentProcessDescriptor
                                                                          returnID:kAutoGenerateReturnID
                                                                     transactionID:kAnyTransactionID];
  [event setParamDescriptor:[NSAppleEventDescriptor descriptorWithString:@"https://a.test/"] forKeyword:keyDirectObject];
  if (forward) [event setParamDescriptor:forward forKeyword:ardia_links::kBringsAppForward];
  [event setAttributeDescriptor:[NSAppleEventDescriptor descriptorWithBoolean:awaited] forKeyword:keyReplyRequestedAttr];
  return event;
}

bool Expect(bool seen, bool wanted, const char *what) {
  if (seen != wanted) fprintf(stderr, "%s: opened in the background is %d\n", what, seen);
  return seen == wanted;
}

}

int main() {
  @autoreleasepool {
    NSAppleEventDescriptor *one = [NSAppleEventDescriptor descriptorWithInt32:1], *yes = [NSAppleEventDescriptor descriptorWithBoolean:YES];
    using ardia_links::OpenedInBackground;
    bool right = Expect(OpenedInBackground(Link(nil, false), false), true, "a link another app opens in the background");
    right &= Expect(OpenedInBackground(Link(one, false), true), false, "a clicked link");
    right &= Expect(OpenedInBackground(Link(one, false), false), false, "a clicked link that arrives before Ardia is in front");
    right &= Expect(OpenedInBackground(Link(yes, false), false), false, "an opened file that arrives before Ardia is in front");
    right &= Expect(OpenedInBackground(Link(nil, false), true), false, "a link while Ardia is in front");
    right &= Expect(OpenedInBackground(Link(nil, true), false), false, "a script that waits for Ardia");
    return right ? 0 : 1;
  }
}
