#pragma once
#include <cstddef>
#include <cstdint>
#include <string_view>

namespace base {

inline bool IsStringUTF8AllowingNoncharacters(std::string_view text) {
  constexpr uint32_t kSmallest[] = {0, 0x80, 0x800, 0x10000};
  for (size_t at = 0; at < text.size();) {
    const uint8_t lead = static_cast<uint8_t>(text[at++]);
    const size_t more = lead < 0x80 ? 0 : (lead & 0xe0) == 0xc0 ? 1 : (lead & 0xf0) == 0xe0 ? 2 : (lead & 0xf8) == 0xf0 ? 3 : 4;
    if (more == 4 || text.size() - at < more) return false;
    uint32_t point = more == 0 ? lead : lead & (0x3fu >> more);
    for (size_t i = 0; i < more; ++i) {
      const uint8_t next = static_cast<uint8_t>(text[at++]);
      if ((next & 0xc0) != 0x80) return false;
      point = (point << 6) | (next & 0x3f);
    }
    if (point < kSmallest[more] || point > 0x10ffff || (point >= 0xd800 && point <= 0xdfff)) return false;
  }
  return true;
}

}
