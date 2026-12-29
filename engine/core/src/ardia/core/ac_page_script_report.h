#ifndef ARDIA_CORE_AC_PAGE_SCRIPT_REPORT_H_
#define ARDIA_CORE_AC_PAGE_SCRIPT_REPORT_H_

#include <stdint.h>

#include <optional>
#include <utility>

namespace ardiacore {

template <typename Document>
class PageScriptReport {
 public:
  void Installed(const Document& document, int32_t script_id) {
    if (script_id > 0) {
      pending_.emplace(document, script_id);
    }
  }

  void Committed(const Document& document) { committed_ = document; }

  bool Ready(const Document& document) {
    if (pending_ && pending_->first != document) {
      pending_.reset();
    }
    return pending_ && committed_ == document;
  }

  std::pair<Document, int32_t> Take() {
    std::pair<Document, int32_t> taken = *pending_;
    pending_.reset();
    reported_ = taken.first;
    return taken;
  }

  std::optional<Document> Released() {
    pending_.reset();
    return std::exchange(reported_, std::nullopt);
  }

 private:
  std::optional<std::pair<Document, int32_t>> pending_;
  std::optional<Document> committed_;
  std::optional<Document> reported_;
};

}

#endif
