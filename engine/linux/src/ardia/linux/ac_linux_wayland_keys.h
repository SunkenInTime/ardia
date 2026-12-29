#ifndef ARDIA_LINUX_AC_LINUX_WAYLAND_KEYS_H_
#define ARDIA_LINUX_AC_LINUX_WAYLAND_KEYS_H_

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <deque>
#include <map>
#include <optional>
#include <string>
#include <utility>

namespace ardiacore::linux_app {

class ClaimedKeys {
 public:
  static constexpr uint32_t kLiveForMs = 10000;
  static constexpr size_t kMostKept = 1024;

  void Claim(uint32_t time, uint32_t key) {
    claims_.emplace_back(time, key);
    std::erase_if(claims_, [time](const std::pair<uint32_t, uint32_t>& claim) {
      return static_cast<uint32_t>(time - claim.first) > kLiveForMs &&
             static_cast<uint32_t>(claim.first - time) > kLiveForMs;
    });
    while (claims_.size() > kMostKept) {
      claims_.pop_front();
    }
  }

  bool Take(uint32_t time, uint32_t key) {
    const auto found =
        std::find(claims_.begin(), claims_.end(), std::make_pair(time, key));
    if (found == claims_.end()) {
      return false;
    }
    claims_.erase(found);
    return true;
  }

  void Clear() { claims_.clear(); }
  size_t size() const { return claims_.size(); }

 private:
  std::deque<std::pair<uint32_t, uint32_t>> claims_;
};

class WantedKeyboardPages {
 public:
  void Want(uint64_t window, uint64_t page) {
    if (window == 0) {
      return;
    }
    if (page == 0) {
      wanted_.erase(window);
      return;
    }
    wanted_[window] = page;
  }

  bool Wants(uint64_t window, uint64_t page) const {
    const auto found = wanted_.find(window);
    return window != 0 && page != 0 && found != wanted_.end() &&
           found->second == page;
  }

  void ForgetWindow(uint64_t window) { wanted_.erase(window); }

  void ForgetPage(uint64_t page) {
    std::erase_if(wanted_,
                  [page](const std::pair<const uint64_t, uint64_t>& wanted) {
                    return wanted.second == page;
                  });
  }

  void Clear() { wanted_.clear(); }

 private:
  std::map<uint64_t, uint64_t> wanted_;
};

enum class KeyboardRequest {
  kGivePageTheKeyboard,
  kReleaseOtherPagesUntilShown,
  kReleaseEveryPage,
};

struct KeyboardPageState {
  bool known = false;
  bool parented_here = false;
  bool shown = false;
  bool attached_here = false;
};

inline KeyboardRequest PlanKeyboardRequest(const KeyboardPageState& page) {
  if (!page.known) {
    return KeyboardRequest::kReleaseEveryPage;
  }
  return page.parented_here && page.shown && page.attached_here
             ? KeyboardRequest::kGivePageTheKeyboard
             : KeyboardRequest::kReleaseOtherPagesUntilShown;
}

struct PageNotice {
  uint64_t page = 0;
  bool gone = false;
  uint64_t committed = 0;
  std::optional<bool> pointer_locked = std::nullopt;
};

class PageNotices {
 public:
  static constexpr size_t kKept = 64;

  void Push(uint64_t page, bool gone) {
    if (page == 0) {
      return;
    }
    if (!gone && !notices_.empty() && notices_.back().page == page &&
        IsFocus(notices_.back())) {
      return;
    }
    notices_.push_back(PageNotice{page, gone, 0});
    Trim();
  }

  void PushCommitted(uint64_t page, uint64_t seq) {
    if (page == 0 || seq == 0) {
      return;
    }
    for (PageNotice& notice : notices_) {
      if (notice.page == page && notice.committed != 0) {
        notice.committed = std::max(notice.committed, seq);
        return;
      }
    }
    notices_.push_back(PageNotice{page, false, seq});
    Trim();
  }

  void PushPointerLock(uint64_t page, bool locked) {
    if (page == 0) {
      return;
    }
    for (PageNotice& notice : notices_) {
      if (notice.page == page && notice.pointer_locked.has_value()) {
        notice.pointer_locked = locked;
        return;
      }
    }
    notices_.push_back(PageNotice{page, false, 0, locked});
    Trim();
  }

  std::optional<PageNotice> Pop() {
    if (notices_.empty()) {
      return std::nullopt;
    }
    PageNotice notice = notices_.front();
    notices_.pop_front();
    return notice;
  }

  void Clear() { notices_.clear(); }
  size_t size() const { return notices_.size(); }

 private:
  static bool IsFocus(const PageNotice& notice) {
    return !notice.gone && notice.committed == 0 &&
           !notice.pointer_locked.has_value();
  }

  bool EraseFirst(bool (*evictable)(const std::deque<PageNotice>&, size_t)) {
    for (size_t index = 0; index < notices_.size(); ++index) {
      if (evictable(notices_, index)) {
        notices_.erase(notices_.begin() + static_cast<std::ptrdiff_t>(index));
        return true;
      }
    }
    return false;
  }

  void Trim() {
    while (notices_.size() > kKept) {
      if (EraseFirst([](const std::deque<PageNotice>& notices, size_t index) {
            return notices[index].committed != 0;
          })) {
        continue;
      }
      if (EraseFirst([](const std::deque<PageNotice>& notices, size_t index) {
            return notices[index].gone;
          })) {
        continue;
      }
      if (EraseFirst([](const std::deque<PageNotice>& notices, size_t index) {
            if (!IsFocus(notices[index])) {
              return false;
            }
            for (size_t later = index + 1; later < notices.size(); ++later) {
              if (IsFocus(notices[later]) &&
                  notices[later].page == notices[index].page) {
                return true;
              }
            }
            return false;
          })) {
        continue;
      }
      return;
    }
  }

  std::deque<PageNotice> notices_;
};

inline std::string PageNoticeJson(const PageNotice& notice) {
  if (notice.committed != 0) {
    return std::string("{\"page\":\"") + std::to_string(notice.page) +
           "\",\"event\":\"committed\",\"seq\":\"" +
           std::to_string(notice.committed) + "\"}";
  }
  if (notice.pointer_locked.has_value()) {
    return std::string("{\"page\":\"") + std::to_string(notice.page) +
           "\",\"event\":\"" +
           (*notice.pointer_locked ? "pointer_locked" : "pointer_unlocked") +
           "\"}";
  }
  return std::string("{\"page\":\"") + std::to_string(notice.page) +
         "\",\"event\":\"" + (notice.gone ? "gone" : "focused") + "\"}";
}

struct PagePlacement {
  int x = 0;
  int y = 0;
  int width = 0;
  int height = 0;
  int clip_x = 0;
  int clip_y = 0;
  int clip_width = 0;
  int clip_height = 0;
};

inline std::optional<PagePlacement> ValidPagePlacement(PagePlacement placement) {
  constexpr int kMaxSide = 1 << 15;
  if (placement.width <= 0 || placement.height <= 0 ||
      placement.width > kMaxSide || placement.height > kMaxSide ||
      placement.clip_width <= 0 || placement.clip_height <= 0) {
    return std::nullopt;
  }
  const int left = std::clamp(placement.clip_x, 0, placement.width);
  const int top = std::clamp(placement.clip_y, 0, placement.height);
  const int right = std::clamp(
      placement.clip_x + std::min(placement.clip_width, kMaxSide), 0,
      placement.width);
  const int bottom = std::clamp(
      placement.clip_y + std::min(placement.clip_height, kMaxSide), 0,
      placement.height);
  if (right <= left || bottom <= top) {
    return std::nullopt;
  }
  placement.clip_x = left;
  placement.clip_y = top;
  placement.clip_width = right - left;
  placement.clip_height = bottom - top;
  return placement;
}

inline constexpr char kRoundPageCornersCapability[] =
    "ArdiaShell.roundPageCorners";

struct PageCorners {
  float upper_left = 0;
  float upper_right = 0;
  float lower_right = 0;
  float lower_left = 0;
};

inline PageCorners ValidPageCorners(const std::array<double, 4>& radii,
                                    const PagePlacement& placement) {
  const double most = std::min(placement.width, placement.height) / 2.0;
  const auto corner = [most](double radius) {
    return std::isfinite(radius)
               ? static_cast<float>(std::clamp(radius, 0.0, most))
               : 0.0f;
  };
  return {corner(radii[0]), corner(radii[1]), corner(radii[2]),
          corner(radii[3])};
}

inline std::pair<int, int> PopupAnchorOffset(const PagePlacement& placement) {
  return {placement.x, placement.y};
}

inline bool PlacementClips(const PagePlacement& placement) {
  return placement.clip_x != 0 || placement.clip_y != 0 ||
         placement.clip_width != placement.width ||
         placement.clip_height != placement.height;
}

}

#endif
