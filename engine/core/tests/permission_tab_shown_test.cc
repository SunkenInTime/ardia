#include <cassert>
#include <optional>

#include "ardia/core/ac_permission_tab_shown.h"

int main() {
  using ardiacore::PermissionTabShown;
  assert(PermissionTabShown(std::nullopt, false) == ardiacore::kChromeDecides);
  assert(PermissionTabShown(std::nullopt, true) == ardiacore::kChromeDecides);
  assert(PermissionTabShown(true, false) == 1);
  assert(PermissionTabShown(true, true) == 1);
  assert(PermissionTabShown(false, false) == 0);
  assert(PermissionTabShown(false, true) == 1);
}
