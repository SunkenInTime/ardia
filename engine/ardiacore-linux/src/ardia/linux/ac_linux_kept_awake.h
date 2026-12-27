#ifndef ARDIA_LINUX_AC_LINUX_KEPT_AWAKE_H_
#define ARDIA_LINUX_AC_LINUX_KEPT_AWAKE_H_

#include <optional>
#include <string_view>
#include <vector>

#include "ardia/linux/ac_linux_tab_sleep.h"
#include "base/auto_reset.h"

namespace performance_manager {
class PageNode;
}

namespace performance_manager::policies {
extern bool (*g_ardia_keeps_page)(const PageNode* page_node);
extern bool (*g_ardia_memory_saver_keeps_page)(const PageNode* page_node);
}

namespace ardiacore {

LinuxTabKeptAwake LinuxTabKeptAwakeNow(content::WebContents* contents);
std::vector<int> LinuxTabKeptAwakeCodesNow(content::WebContents* contents);

void AskBeforeLinuxDiscards();

class LinuxKeepsPausedForSleepQuestion {
 public:
  explicit LinuxKeepsPausedForSleepQuestion(std::string_view method) {
    if (method == "sleepIfHidden" || method == "sleepIfUnused") {
      paused_.emplace(&performance_manager::policies::g_ardia_keeps_page,
                      nullptr);
    }
  }

 private:
  std::optional<base::AutoReset<bool (*)(const performance_manager::PageNode*)>>
      paused_;
};

}

#endif
