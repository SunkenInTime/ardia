#pragma once
#include <compare>
#include <cstdint>

namespace base {

struct TimeDelta {
  int64_t milliseconds = 0;
  auto operator<=>(const TimeDelta&) const = default;
};
constexpr TimeDelta Milliseconds(int64_t value) { return {value}; }
constexpr TimeDelta Seconds(int64_t value) { return {value * 1000}; }

struct TimeTicks {
  static inline int64_t now = 0;
  static TimeTicks Now() { return {now}; }
  TimeDelta operator-(const TimeTicks& other) const { return {at - other.at}; }
  int64_t at = 0;
};

}
