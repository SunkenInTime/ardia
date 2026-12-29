#import <AppKit/AppKit.h>
#import <mach-o/dyld.h>

#import "code_range.h"

#include <cstdio>
#include <cstdlib>
#include <cstring>

extern "C" bool ArdiaProbeCallsBack(bool (*callback)(void));

@interface ArdiaHostWindow : NSObject
@end

@implementation ArdiaHostWindow
@end

namespace {

using ardia_code_range::AnyAddressIn;
using ardia_code_range::CodeRange;
using ardia_code_range::TextOfImageHolding;

CodeRange gProbe;
NSString *gProbeImage;

struct DyldImage {
  CodeRange text;
  intptr_t slide = 0;
  NSString *name;
};

DyldImage DyldImageHolding(const void *address) {
  Dl_info info = {};
  if (!dladdr(address, &info)) return {};
  for (uint32_t index = 0; index < _dyld_image_count(); index++) {
    const auto *header = reinterpret_cast<const struct mach_header_64 *>(_dyld_get_image_header(index));
    if (header != info.dli_fbase) continue;
    const auto *command = reinterpret_cast<const struct load_command *>(header + 1);
    for (uint32_t seen = 0; seen < header->ncmds; seen++) {
      if (command->cmd == LC_SEGMENT_64) {
        const auto *segment = reinterpret_cast<const struct segment_command_64 *>(command);
        if (strcmp(segment->segname, "__TEXT") == 0) {
          const intptr_t slide = _dyld_get_image_vmaddr_slide(index);
          const uintptr_t start = static_cast<uintptr_t>(segment->vmaddr + slide);
          return {{start, start + static_cast<uintptr_t>(segment->vmsize)}, slide, @(info.dli_fname).lastPathComponent};
        }
      }
      command = reinterpret_cast<const struct load_command *>(reinterpret_cast<const char *>(command) + command->cmdsize);
    }
  }
  return {};
}

uintptr_t HeaderOf(const void *address) {
  Dl_info info = {};
  return dladdr(address, &info) ? reinterpret_cast<uintptr_t>(info.dli_fbase) : 0;
}

bool SameRange(CodeRange found, CodeRange expected) {
  return found.end && found.start == expected.start && found.end == expected.end;
}

bool SymbolsMention(NSString *image) {
  for (NSString *frame in NSThread.callStackSymbols)
    if ([frame containsString:image]) return true;
  return false;
}

bool AddressesSeeProbe() {
  return AnyAddressIn(gProbe, NSThread.callStackReturnAddresses);
}

bool SymbolsSeeProbe() {
  return SymbolsMention(gProbeImage);
}

bool EnumeratedSees(CodeRange range) {
  __block bool seen = false;
  [@[ @1 ] enumerateObjectsUsingBlock:^(id, NSUInteger, BOOL *) {
    seen = AnyAddressIn(range, NSThread.callStackReturnAddresses);
  }];
  return seen;
}

bool EnumeratedSymbolsMention(NSString *image) {
  __block bool seen = false;
  [@[ @1 ] enumerateObjectsUsingBlock:^(id, NSUInteger, BOOL *) {
    seen = SymbolsMention(image);
  }];
  return seen;
}

}

int main() {
  @autoreleasepool {
    const void *probeClass = (__bridge const void *)NSClassFromString(@"ArdiaProbeWindow");
    const void *hostClass = (__bridge const void *)NSClassFromString(@"ArdiaHostWindow");
    const void *arrayClass = (__bridge const void *)NSArray.class;
    const void *appKitClass = (__bridge const void *)NSWindow.class;
    const DyldImage probe = DyldImageHolding(probeClass);
    const DyldImage host = DyldImageHolding(hostClass);
    const DyldImage collections = DyldImageHolding(arrayClass);
    const DyldImage appKit = DyldImageHolding(appKitClass);
    gProbe = TextOfImageHolding(probeClass);
    gProbeImage = probe.name;
    const CodeRange collectionsText = TextOfImageHolding(arrayClass);
    void *heap = malloc(64);
    NSDictionary *report = @{
      @"probeImage" : probe.name ?: @"",
      @"probeSlid" : @(probe.slide != 0),
      @"probeMatchesDyld" : @(SameRange(gProbe, probe.text)),
      @"probeStartsAtHeader" : @(gProbe.start == HeaderOf(probeClass)),
      @"hostMatchesDyld" : @(SameRange(TextOfImageHolding(hostClass), host.text)),
      @"collectionsMatchesDyld" : @(SameRange(collectionsText, collections.text)),
      @"appKitMatchesDyld" : @(SameRange(TextOfImageHolding(appKitClass), appKit.text)),
      @"probeCodeInside" : @(gProbe.Contains(reinterpret_cast<uintptr_t>(&ArdiaProbeCallsBack))),
      @"hostCodeOutside" : @(!gProbe.Contains(reinterpret_cast<uintptr_t>(&AddressesSeeProbe))),
      @"throughProbe" : @(ArdiaProbeCallsBack(AddressesSeeProbe)),
      @"symbolsThroughProbe" : @(ArdiaProbeCallsBack(SymbolsSeeProbe)),
      @"direct" : @(AddressesSeeProbe()),
      @"symbolsDirect" : @(SymbolsSeeProbe()),
      @"throughCollections" : @(EnumeratedSees(collectionsText)),
      @"symbolsThroughCollections" : @(EnumeratedSymbolsMention(collections.name ?: @"?")),
      @"emptyRangeSeesNothing" : @(!AnyAddressIn({}, NSThread.callStackReturnAddresses)),
      @"nullHoldsNothing" : @(TextOfImageHolding(nullptr).end == 0),
      @"heapHoldsNothing" : @(TextOfImageHolding(heap).end == 0),
    };
    free(heap);
    NSData *output = [NSJSONSerialization dataWithJSONObject:report options:NSJSONWritingSortedKeys error:nil];
    if (!output) return 65;
    return fwrite(output.bytes, 1, output.length, stdout) != output.length;
  }
}
