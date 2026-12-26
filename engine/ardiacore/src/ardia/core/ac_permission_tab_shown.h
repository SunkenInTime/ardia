// Copyright 2026 Ardia. Apache-2.0.

#ifndef ARDIA_CORE_AC_PERMISSION_TAB_SHOWN_H_
#define ARDIA_CORE_AC_PERMISSION_TAB_SHOWN_H_

#include <optional>

namespace ardiacore {

inline constexpr int kChromeDecides = -1;

constexpr int PermissionTabShown(std::optional<bool> shown_by_host,
                                 bool page_visible) {
  if (!shown_by_host) {
    return kChromeDecides;
  }
  return *shown_by_host || page_visible;
}

}

#endif
