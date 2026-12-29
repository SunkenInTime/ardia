#include <cassert>
#include <cstdio>

#include "ardia/desktop/ac_desktop_page_keys.h"

using ardia::desktop_keys::IsUnhandledEscape;
using ardia::desktop_keys::KeyPressesPage;
using ardia::desktop_keys::PageKey;
using ardia::desktop_keys::PageTakesEscape;

int main() {
  assert(IsUnhandledEscape({.raw_key_down = true, .key_code = 0x1B}));
  assert(!IsUnhandledEscape({.raw_key_down = false, .key_code = 0x1B}));
  assert(!IsUnhandledEscape({.raw_key_down = true, .key_code = 0x0D}));
  assert(!IsUnhandledEscape({.raw_key_down = true, .key_code = 0x1B, .control = true}));
  assert(!IsUnhandledEscape({.raw_key_down = true, .key_code = 0x1B, .alt = true}));
  assert(!IsUnhandledEscape({.raw_key_down = true, .key_code = 0x1B, .meta = true}));
  assert(!IsUnhandledEscape({}));
  assert(PageTakesEscape(true, true, true));
  assert(!PageTakesEscape(false, true, true));
  assert(!PageTakesEscape(true, false, true));
  assert(!PageTakesEscape(true, true, false));
  constexpr int kNeverCount[] = {0,    0x10, 0x11, 0x12, 0x14, 0x5B, 0x5C, 0x90, 0x91, 0xA0,
                                 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xE1};
  for (int key = 0; key <= 0xFF; ++key) {
    bool never = false;
    for (int code : kNeverCount) never = never || code == key;
    assert(KeyPressesPage({.key_code = key}) == !never);
    assert(!KeyPressesPage({.key_code = key, .repeat = true}));
    assert(!KeyPressesPage({.key_code = key, .character = true}));
  }
  std::puts("ok");
  return 0;
}
