#ifndef ARDIA_DESKTOP_AC_DESKTOP_EXTENSION_TAB_SHOWS_H_
#define ARDIA_DESKTOP_AC_DESKTOP_EXTENSION_TAB_SHOWS_H_

#include <cstdint>
#include <map>
#include <optional>
#include <string>
#include <utility>
#include <vector>

namespace ardia::desktop {

struct ExtensionTabAsk {
  uint64_t id = 0;
  bool announce = false;
};

template <typename Done>
class ExtensionTabShows {
 public:
  const std::string& Wanted(uint64_t parent, const std::string& shown) const {
    auto latest = wanted_.find(parent);
    auto pending =
        latest == wanted_.end() ? shows_.end() : shows_.find(latest->second);
    return pending == shows_.end() ? shown : pending->second.first;
  }

  std::optional<ExtensionTabAsk> Ask(const std::string& key,
                                     uint64_t parent,
                                     const std::string& shown,
                                     Done done) {
    const bool pending = Wanted(parent, shown) == key;
    if (pending && shown == key) {
      return std::nullopt;
    }
    const uint64_t id = ++last_;
    shows_.emplace(id, std::make_pair(key, std::move(done)));
    wanted_[parent] = id;
    return ExtensionTabAsk{.id = id, .announce = !pending};
  }

  std::optional<Done> Expire(uint64_t id) {
    auto found = shows_.find(id);
    if (found == shows_.end()) {
      return std::nullopt;
    }
    std::optional<Done> done(std::move(found->second.second));
    shows_.erase(found);
    return done;
  }

  std::vector<Done> Finish(const std::string& key) {
    std::vector<Done> waiting;
    for (auto show = shows_.begin(); show != shows_.end();) {
      if (show->second.first == key) {
        waiting.push_back(std::move(show->second.second));
        show = shows_.erase(show);
      } else {
        ++show;
      }
    }
    return waiting;
  }

  std::vector<Done> TakeAll() {
    wanted_.clear();
    std::vector<Done> waiting;
    for (auto& [id, show] : std::exchange(shows_, {})) {
      waiting.push_back(std::move(show.second));
    }
    return waiting;
  }

 private:
  std::map<uint64_t, std::pair<std::string, Done>> shows_;
  std::map<uint64_t, uint64_t> wanted_;
  uint64_t last_ = 0;
};

}

#endif
