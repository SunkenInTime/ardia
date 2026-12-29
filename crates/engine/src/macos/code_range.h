#pragma once

#import <Foundation/Foundation.h>
#import <dlfcn.h>
#import <mach-o/getsect.h>
#import <mach-o/loader.h>

#include <cstdint>

namespace ardia_code_range {

struct CodeRange {
  uintptr_t start = 0;
  uintptr_t end = 0;
  bool Contains(uintptr_t address) const { return address >= start && address < end; }
};

inline CodeRange TextOfImageHolding(const void *address) {
  Dl_info image = {};
  if (!address || !dladdr(address, &image) || !image.dli_fbase) return {};
  unsigned long size = 0;
  uint8_t *text = getsegmentdata(static_cast<const struct mach_header_64 *>(image.dli_fbase), "__TEXT", &size);
  if (!text || !size) return {};
  const uintptr_t start = reinterpret_cast<uintptr_t>(text);
  return {start, start + size};
}

inline bool AnyAddressIn(CodeRange range, NSArray<NSNumber *> *addresses) {
  if (!range.end) return false;
  for (NSNumber *address in addresses)
    if (range.Contains(address.unsignedLongValue)) return true;
  return false;
}

}
