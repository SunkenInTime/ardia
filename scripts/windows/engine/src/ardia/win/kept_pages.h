#ifndef ARDIA_WIN_KEPT_PAGES_H_
#define ARDIA_WIN_KEPT_PAGES_H_

#include <optional>
#include <string_view>
#include <vector>

#include "ardia/desktop/ac_desktop_sleep_core.h"
#include "base/auto_reset.h"

namespace content {
class WebContents;
}

namespace performance_manager {
class PageNode;
}

namespace performance_manager::policies {
extern bool (*g_ardia_keeps_page)(const PageNode* page_node);
}

namespace ardia_win {

inline constexpr int kAnswersForm =
    ardia::desktop::kDesktopKeptByPostedDocument;
inline constexpr int kRunsDownload = ardia::desktop::kDesktopKeptByDownload;
inline constexpr int kOpensLivePage = ardia::desktop::kDesktopKeptByOpenedPage;
inline constexpr int kUnsavedAfterUse =
    ardia::desktop::kDesktopKeptByBeforeUnload;
inline constexpr int kHoldsWebLock = ardia::desktop::kDesktopKeptByWebLock;
inline constexpr int kHoldsBlockingIndexedDBLock =
    ardia::desktop::kDesktopKeptByIndexedDBLock;
inline constexpr int kLiveConnection = ardia::desktop::kDesktopKeptByLiveWebRTC;
inline constexpr int kInspectedByAnotherClient =
    ardia::desktop::kDesktopKeptByDevToolsClient;

std::vector<int> KeptBy(const performance_manager::PageNode* page);
std::vector<int> TabKeptBy(content::WebContents* contents);

void AskBeforeDiscards();

class OwnReasonsPausedForSleepQuestion {
 public:
  explicit OwnReasonsPausedForSleepQuestion(std::string_view method) {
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
