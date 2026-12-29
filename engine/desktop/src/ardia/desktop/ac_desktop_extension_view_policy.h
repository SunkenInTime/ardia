#ifndef ARDIA_DESKTOP_AC_DESKTOP_EXTENSION_VIEW_POLICY_H_
#define ARDIA_DESKTOP_AC_DESKTOP_EXTENSION_VIEW_POLICY_H_

#include <cmath>
#include <cstdint>
#include <map>
#include <optional>
#include <string>
#include <utility>

namespace ardia::desktop {

inline bool UsableContentScale(float scale) {
  return std::isfinite(scale) && scale > 0;
}

class PopupSizeReport {
 public:
  bool Take(int width, int height, float scale) {
    const bool rescaled = UsableContentScale(scale) &&
                          std::fabs(scale - scale_) > kScaleTolerance;
    if (sized_ && width == width_ && height == height_ && !rescaled) {
      return false;
    }
    sized_ = true;
    width_ = width;
    height_ = height;
    if (rescaled) {
      scale_ = scale;
    }
    return true;
  }

  bool Rescale(float scale) { return sized_ && Take(width_, height_, scale); }

  bool sized() const { return sized_; }
  int width() const { return width_; }
  int height() const { return height_; }
  float scale() const { return scale_; }

 private:
  static constexpr float kScaleTolerance = 1e-3f;
  bool sized_ = false;
  int width_ = 0;
  int height_ = 0;
  float scale_ = 0;
};

template <typename Browser, typename Hosted, typename Window, typename Profile>
Browser* ShownBrowserIn(const std::map<Browser*, Hosted>& hosted,
                        const std::map<Window, Browser*>& actions,
                        Window window,
                        Profile* profile) {
  if (auto action = actions.find(window); action != actions.end()) {
    auto found = hosted.find(action->second);
    if (found != hosted.end() && found->second.parent == window &&
        !found->second.shown.empty() && action->second->GetProfile() == profile) {
      return action->second;
    }
  }
  for (const auto& [browser, slot] : hosted) {
    if (slot.parent == window && !slot.shown.empty() &&
        browser->GetProfile() == profile) {
      return browser;
    }
  }
  return nullptr;
}

template <typename Browser, typename Hosted, typename Window, typename Profile>
Browser* ExtensionViewBrowser(const std::map<Browser*, Hosted>& hosted,
                              const std::map<Window, Browser*>& actions,
                              Window window,
                              Profile* profile,
                              const std::string& source,
                              Browser* owner,
                              bool popup) {
  if (source.empty()) {
    return ShownBrowserIn(hosted, actions, window, profile);
  }
  auto found = hosted.find(owner);
  if (!owner || found == hosted.end() || found->second.parent != window ||
      owner->GetProfile() != profile) {
    return nullptr;
  }
  if (found->second.shown == source) {
    return owner;
  }
  auto action = actions.find(window);
  if (!popup || action == actions.end() || action->second != owner) {
    return nullptr;
  }
  for (const auto& entry : hosted) {
    if (entry.second.parent == window && !entry.second.shown.empty()) {
      return nullptr;
    }
  }
  return owner;
}

inline bool PopupRequestIsOver(bool loaded, bool drawn, bool taken_by_app) {
  return loaded && (taken_by_app || !drawn);
}

template <typename Answer>
class ExtensionPopupRequests {
 public:
  std::optional<int> Begin(const std::string& page_key,
                           const void* browser,
                           uint64_t window,
                           std::string extension_id,
                           Answer& answer,
                           Answer& replaced) {
    if (!answer || page_key.empty() || window == 0) {
      return std::nullopt;
    }
    replaced = std::exchange(answer_, std::move(answer));
    page_key_ = page_key;
    browser_ = browser;
    window_ = window;
    extension_id_ = std::move(extension_id);
    current_ = ++last_;
    return current_;
  }

  bool IsWaiting(int request,
                 const void* browser,
                 uint64_t window,
                 const std::string& extension_id) const {
    return request != 0 && request == current_ && browser == browser_ &&
           window == window_ && extension_id == extension_id_;
  }

  int Move(const std::string& page_key, const void* browser, uint64_t window) {
    const int request = RequestOf(page_key);
    if (request == 0 || window != window_) {
      return request;
    }
    browser_ = browser;
    return 0;
  }

  std::optional<Answer> Finish(int request) {
    if (request == 0 || request != current_) {
      return std::nullopt;
    }
    current_ = 0;
    return std::exchange(answer_, Answer());
  }

  int RequestOf(const std::string& page_key) const {
    return page_key == page_key_ ? current_ : 0;
  }

  int current() const { return current_; }
  const void* browser() const { return browser_; }

 private:
  int last_ = 0;
  int current_ = 0;
  std::string page_key_;
  const void* browser_ = nullptr;
  uint64_t window_ = 0;
  std::string extension_id_;
  Answer answer_{};
};

}

#endif
