#ifndef ARDIA_DESKTOP_AC_DESKTOP_EXTENSION_TAB_SHOWS_H_
#define ARDIA_DESKTOP_AC_DESKTOP_EXTENSION_TAB_SHOWS_H_

#include <cstdint>
#include <map>
#include <optional>
#include <string>
#include <utility>
#include <vector>

namespace ardia::desktop_extension_windows {

template <typename Done>
class TabShows {
 public:
  std::optional<uint64_t> Ask(uint64_t app_window,
                              const std::string& key,
                              const std::string& shown,
                              Done done) {
    auto sent = sent_to_.find(app_window);
    if (shown == key && (sent == sent_to_.end() || sent->second == key)) {
      return std::nullopt;
    }
    sent_to_[app_window] = key;
    waiting_.emplace(++last_, std::make_pair(key, std::move(done)));
    return last_;
  }

  std::vector<Done> Shown(const std::string& key) {
    std::erase_if(sent_to_,
                  [&key](const auto& sent) { return sent.second == key; });
    return Take([&key](uint64_t, const std::string& waiting) {
      return waiting == key;
    });
  }

  std::vector<Done> Expire(uint64_t id) {
    return Take([id](uint64_t waiting, const std::string&) {
      return waiting == id;
    });
  }

  std::vector<Done> Stop() {
    sent_to_.clear();
    return Take([](uint64_t, const std::string&) { return true; });
  }

 private:
  template <typename Matches>
  std::vector<Done> Take(Matches matches) {
    std::vector<Done> taken;
    for (auto it = waiting_.begin(); it != waiting_.end();) {
      if (matches(it->first, it->second.first)) {
        taken.push_back(std::move(it->second.second));
        it = waiting_.erase(it);
      } else {
        ++it;
      }
    }
    return taken;
  }

  std::map<uint64_t, std::pair<std::string, Done>> waiting_;
  std::map<uint64_t, std::string> sent_to_;
  uint64_t last_ = 0;
};

}

#endif
