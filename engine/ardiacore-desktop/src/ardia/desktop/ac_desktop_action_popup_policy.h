#ifndef ARDIA_DESKTOP_AC_DESKTOP_ACTION_POPUP_POLICY_H_
#define ARDIA_DESKTOP_AC_DESKTOP_ACTION_POPUP_POLICY_H_

#include <cstdint>
#include <optional>
#include <string>
#include <utility>

namespace ardia::desktop {

template <typename Shown>
class PendingActionPopup {
 public:
  std::optional<Shown> Expect(std::string extension_id, Shown shown) {
    std::optional<Shown> earlier = TakeAny();
    extension_id_ = std::move(extension_id);
    shown_.emplace(std::move(shown));
    ++turn_;
    return earlier;
  }

  std::optional<Shown> Take(const std::string& extension_id) {
    return shown_ && extension_id_ == extension_id ? TakeAny() : std::nullopt;
  }

  std::optional<Shown> Expire(uint64_t turn) {
    return turn == turn_ ? TakeAny() : std::nullopt;
  }

  std::optional<Shown> TakeAny() {
    return std::exchange(shown_, std::nullopt);
  }

  uint64_t turn() const { return turn_; }

 private:
  std::string extension_id_;
  std::optional<Shown> shown_;
  uint64_t turn_ = 0;
};

}

#endif
