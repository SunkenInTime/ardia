#ifndef ARDIA_DESKTOP_AC_DESKTOP_PAGE_POLICY_H_
#define ARDIA_DESKTOP_AC_DESKTOP_PAGE_POLICY_H_

#include <algorithm>
#include <cstddef>
#include <map>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace ardia::desktop_page {

inline constexpr size_t kMaxKindBytes = 32;
inline constexpr size_t kMaxMessageBytes = 64 * 1024;
inline constexpr size_t kMaxScriptBytes = 1024 * 1024;

struct MessageRule {
  std::string_view kind;
  bool main_only = false;
  bool held = false;
};

inline constexpr MessageRule kMessageRules[] = {
    {.kind = "hello", .held = true},
    {.kind = "autoplayBlocked"},
    {.kind = "exclusive"},
    {.kind = "peekGone"},
    {.kind = "fullscreenRefused"},
    {.kind = "pipCaptions"},
    {.kind = "faviconLinks", .main_only = true},
    {.kind = "scroll", .main_only = true},
    {.kind = "scrollDirectionAsk", .main_only = true},
    {.kind = "selection", .main_only = true},
};

inline constexpr const MessageRule* RuleFor(std::string_view kind) {
  for (const MessageRule& rule : kMessageRules) {
    if (rule.kind == kind) {
      return &rule;
    }
  }
  return nullptr;
}

inline constexpr bool EnvelopeFits(std::string_view kind,
                                   std::string_view json) {
  return !kind.empty() && kind.size() <= kMaxKindBytes &&
         json.size() <= kMaxMessageBytes;
}

struct FrameFacts {
  bool in_this_tab = false;
  bool live = false;
  bool active = false;
  bool in_primary_page = false;
  bool web_document = false;
  bool main = false;
};

inline constexpr bool MayTalk(const FrameFacts& frame) {
  return frame.in_this_tab && frame.live && frame.active &&
         frame.in_primary_page && frame.web_document;
}

inline constexpr bool MaySend(const MessageRule& rule,
                              const FrameFacts& frame) {
  return MayTalk(frame) && (frame.main || !rule.main_only);
}

class MessageBudget {
 public:
  static constexpr double kMessages = 64;
  static constexpr double kMessagesPerSecond = 32;
  static constexpr double kBytes = 512 * 1024;
  static constexpr double kBytesPerSecond = 256 * 1024;
  static constexpr int kRefusalsBeforeMute = 256;

  bool Admit(double now_seconds, size_t bytes) {
    if (muted_) {
      return false;
    }
    if (at_ >= 0 && now_seconds > at_) {
      const double elapsed = now_seconds - at_;
      messages_ = std::min(kMessages, messages_ + elapsed * kMessagesPerSecond);
      bytes_ = std::min(kBytes, bytes_ + elapsed * kBytesPerSecond);
    }
    if (at_ < 0 || now_seconds > at_) {
      at_ = now_seconds;
    }
    const double cost = static_cast<double>(bytes);
    if (messages_ >= 1 && bytes_ >= cost) {
      messages_ -= 1;
      bytes_ -= cost;
      return true;
    }
    muted_ = ++refusals_ >= kRefusalsBeforeMute;
    return false;
  }

  bool muted() const { return muted_; }
  void Reset() { *this = MessageBudget(); }

 private:
  double messages_ = kMessages;
  double bytes_ = kBytes;
  double at_ = -1;
  int refusals_ = 0;
  bool muted_ = false;
};

class HeldMessages {
 public:
  static constexpr size_t kMaxHeld = 64;
  static constexpr size_t kMaxHeldBytes = 16 * 1024;
  static constexpr size_t kMaxHeldTotalBytes = 256 * 1024;

  struct Message {
    std::string frame;
    std::string kind;
    std::string json;
  };

  bool Hold(const MessageRule& rule,
            std::string_view frame,
            std::string_view json) {
    if (!rule.held || json.size() > kMaxHeldBytes) {
      return false;
    }
    Key key{std::string(frame), std::string(rule.kind)};
    auto found = held_.find(key);
    const size_t replaced = found == held_.end() ? 0 : found->second.size();
    if ((found == held_.end() && held_.size() >= kMaxHeld) ||
        bytes_ - replaced + json.size() > kMaxHeldTotalBytes) {
      return false;
    }
    bytes_ = bytes_ - replaced + json.size();
    held_[std::move(key)] = std::string(json);
    return true;
  }

  void Settle(const MessageRule& rule, std::string_view frame) {
    auto found = held_.find(Key{std::string(frame), std::string(rule.kind)});
    if (found != held_.end()) {
      bytes_ -= found->second.size();
      held_.erase(found);
    }
  }

  void Forget(std::string_view frame) {
    std::erase_if(held_, [&](const auto& entry) {
      if (entry.first.first != frame) {
        return false;
      }
      bytes_ -= entry.second.size();
      return true;
    });
  }

  void Clear() {
    held_.clear();
    bytes_ = 0;
  }

  std::vector<Message> Take() {
    std::vector<Message> taken;
    for (auto& [key, json] : held_) {
      taken.push_back({key.first, key.second, std::move(json)});
    }
    Clear();
    return taken;
  }

  size_t size() const { return held_.size(); }
  size_t bytes() const { return bytes_; }

 private:
  using Key = std::pair<std::string, std::string>;
  std::map<Key, std::string> held_;
  size_t bytes_ = 0;
};

}

#endif
