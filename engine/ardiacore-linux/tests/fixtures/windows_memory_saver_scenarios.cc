#include <cassert>
#include <cstdio>
#include <functional>
#include <vector>

#include "ardia/desktop/ac_desktop_page_in_use.h"
#include "ardia/win/host.h"
#include "ardia/win/kept_pages.h"
#include "components/performance_manager/public/graph/page_node.h"
#include "content/public/browser/web_contents.h"

namespace policies = performance_manager::policies;

namespace performance_manager::policies {
bool (*g_ardia_keeps_page)(const PageNode* page_node) = nullptr;
bool (*g_ardia_memory_saver_keeps_page)(const PageNode* page_node) = nullptr;
}

namespace {

struct Tab {
  content::DownloadManager downloads;
  content::BrowserContext context;
  content::RenderFrameHost frame;
  content::WebContents contents;
  performance_manager::FrameNode node;
  performance_manager::PageNode page;
  download::DownloadItem file;
  bool timer = true;
  bool asleep = false;

  Tab() {
    context.manager = &downloads;
    contents.context = &context;
    contents.main = &frame;
    page.web_contents = &contents;
    page.mains = {&node};
    file.contents = &contents;
    downloads.items = {&file};
  }

  void TimerEnds() {
    assert(timer);
    timer = policies::g_ardia_memory_saver_keeps_page &&
            policies::g_ardia_memory_saver_keeps_page(&page);
    asleep = !timer && !(policies::g_ardia_keeps_page && policies::g_ardia_keeps_page(&page));
  }
};

}

int main() {
  ardia_win::AskBeforeDiscards();

  Tab plain;
  plain.TimerEnds();
  assert(plain.asleep);

  struct Reason {
    int code;
    std::function<void(Tab&, bool)> set;
  };
  const std::vector<Reason> reasons = {
      {ardia_win::kRunsDownload,
       [](Tab& tab, bool on) {
         tab.file.state = on ? download::DownloadItem::IN_PROGRESS : download::DownloadItem::COMPLETE;
       }},
      {ardia_win::kOpensLivePage, [](Tab&, bool on) { ardia_win::Host::Get()->opens_live_page = on; }},
      {ardia_win::kUnsavedAfterUse,
       [](Tab& tab, bool on) { tab.node.used = tab.frame.before_unload = on; }},
      {ardia_win::kHoldsWebLock, [](Tab& tab, bool on) { tab.node.web_lock = on; }},
      {ardia_win::kHoldsBlockingIndexedDBLock, [](Tab& tab, bool on) { tab.node.indexed_db_lock = on; }},
      {ardia_win::kLiveConnection, [](Tab& tab, bool on) { tab.frame.live_connection = on; }},
      {ardia_win::kLiveConnection, [](Tab& tab, bool on) { tab.page.uses_web_rtc = on; }},
  };
  for (const Reason& reason : reasons) {
    for (int rounds = 1; rounds <= 3; ++rounds) {
      Tab tab;
      reason.set(tab, true);
      assert((ardia_win::KeptBy(&tab.page) == std::vector<int>{reason.code}));
      for (int round = 0; round < rounds; ++round) {
        tab.TimerEnds();
        assert(!tab.asleep);
        assert(tab.timer && "a kept tab is asked again");
      }
      reason.set(tab, false);
      tab.TimerEnds();
      assert(tab.asleep && !tab.timer);
    }
  }
  std::puts("windows memory saver scenarios passed");
}
