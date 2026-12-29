#ifndef ARDIA_LINUX_AC_LINUX_CORE_DUMP_POLICY_H_
#define ARDIA_LINUX_AC_LINUX_CORE_DUMP_POLICY_H_

#include <fcntl.h>
#include <unistd.h>

#include <cstdint>
#include <optional>
#include <string>
#include <string_view>

namespace ardiacore::linux_core_dumps {

inline constexpr char kFilterOfThisProcess[] = "/proc/self/coredump_filter";
inline constexpr char kWantedVariable[] = "ARDIA_CORE_DUMPS";
inline constexpr std::string_view kWantsFullDumps = "full";
inline constexpr uint32_t kKernelDefault = 0x33;
inline constexpr uint32_t kFileHeadersOnly = 0x10;

inline std::optional<uint32_t> ParseFilter(std::string_view text) {
  if (text.ends_with('\n')) {
    text.remove_suffix(1);
  }
  if (text.empty() || text.size() > 8) {
    return std::nullopt;
  }
  uint32_t filter = 0;
  for (const char digit : text) {
    const bool number = digit >= '0' && digit <= '9';
    if (!number && (digit < 'a' || digit > 'f')) {
      return std::nullopt;
    }
    filter = filter * 16 + static_cast<uint32_t>(number ? digit - '0' : digit - 'a' + 10);
  }
  return filter;
}

inline std::optional<std::string_view> FilterWithoutMemory(std::string_view current,
                                                           std::string_view wanted) {
  const std::optional<uint32_t> filter = ParseFilter(current);
  if (wanted == kWantsFullDumps || !filter || (*filter & ~kKernelDefault) != 0 ||
      (*filter & ~kFileHeadersOnly) == 0) {
    return std::nullopt;
  }
  return (*filter & kFileHeadersOnly) != 0 ? "0x10" : "0x0";
}

inline void KeepMemoryOutOfCoreDumps(const char* setting, std::string_view wanted) {
  const int file = open(setting, O_RDWR | O_CLOEXEC);
  if (file < 0) {
    return;
  }
  std::string current(16, '\0');
  const ssize_t length = read(file, current.data(), current.size());
  if (length > 0) {
    current.resize(static_cast<size_t>(length));
    if (const auto reduced = FilterWithoutMemory(current, wanted)) {
      [[maybe_unused]] const ssize_t written =
          pwrite(file, reduced->data(), reduced->size(), 0);
    }
  }
  close(file);
}

}

#endif
