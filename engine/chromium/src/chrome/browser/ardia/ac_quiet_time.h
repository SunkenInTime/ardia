#ifndef CHROME_BROWSER_ARDIA_AC_QUIET_TIME_H_
#define CHROME_BROWSER_ARDIA_AC_QUIET_TIME_H_

#include <algorithm>
#include <cstdint>

namespace ardia {

inline constexpr int64_t kQuietBeatMs = 500;
inline constexpr int64_t kMostQuietPerBeatMs = 1000;

class QuietTime {
 public:
  explicit QuietTime(int64_t now_ms) : heard_ms_(now_ms), beat_ms_(now_ms) {}

  void Heard(int64_t now_ms) { heard_ms_ = std::max(heard_ms_, now_ms); }

  void Beat(int64_t now_ms) {
    const int64_t blocked_ms = now_ms - beat_ms_ - kMostQuietPerBeatMs;
    if (blocked_ms > 0) {
      heard_ms_ = std::min(now_ms, heard_ms_ + blocked_ms);
    }
    beat_ms_ = std::max(beat_ms_, now_ms);
  }

  int64_t QuietMs(int64_t now_ms) const {
    return std::max<int64_t>(0, now_ms - heard_ms_);
  }

 private:
  int64_t heard_ms_;
  int64_t beat_ms_;
};

}

#endif
