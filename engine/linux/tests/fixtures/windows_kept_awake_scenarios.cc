#include <cassert>
#include <cstdio>
#include <string_view>
#include <vector>

#include "ardia/win/kept_pages.h"
#include "chrome/browser/performance_manager/policies/discard_eligibility_policy.h"
#include "chrome/browser/performance_manager/policies/page_discarding_helper.h"
#include "components/performance_manager/public/graph/page_node.h"
#include "components/performance_manager/public/performance_manager.h"
#include "content/public/browser/web_contents.h"

namespace policies = performance_manager::policies;
using performance_manager::PageNode;
using performance_manager::PerformanceManager;
using R = policies::CannotDiscardReason;

namespace performance_manager::policies {
bool (*g_ardia_keeps_page)(const PageNode* page_node) = nullptr;
}

namespace {

std::vector<int> own_reasons;

bool KeepsPage(const PageNode*) {
  return !own_reasons.empty();
}

struct World {
  content::WebContents contents;
  performance_manager::Graph graph;
  PageNode page;
  policies::DiscardEligibilityPolicy eligibility;
  policies::PageDiscardingHelper discarding;

  explicit World(std::vector<R> chromium) {
    page.graph = &graph;
    graph.eligibility = &eligibility;
    graph.discarding = &discarding;
    eligibility.reasons = chromium;
    eligibility.result = chromium.empty() ? policies::CanDiscardResult::kEligible
                                          : policies::CanDiscardResult::kProtected;
    PerformanceManager::available = true;
    PerformanceManager::contents = &contents;
    PerformanceManager::page = &page;
    policies::g_ardia_keeps_page = &KeepsPage;
  }

  std::vector<int> Ask(std::string_view method) {
    base::ListValue answer;
    {
      ardia_win::OwnReasonsPausedForSleepQuestion chromium_reasons_only(method);
      answer = method == "sleepIfUnused"
                   ? ardia::desktop::SleepDesktopTabIfUnused(&contents, 60, own_reasons)
                   : ardia::desktop::SleepDesktopTabIfHidden(&contents, 60, own_reasons);
    }
    assert(policies::g_ardia_keeps_page == &KeepsPage);
    std::vector<int> codes;
    for (size_t index = 0; index < answer.size(); ++index) {
      codes.push_back(answer[index].GetInt());
    }
    return codes;
  }
};

}

int main() {
  const int typed = static_cast<int>(R::kUserEdits);
  const int notifications = static_cast<int>(R::kNotificationsEnabled);
  for (std::string_view method : {"sleepIfHidden", "sleepIfUnused"}) {
    for (int own : {ardia_win::kLiveConnection, ardia_win::kHoldsWebLock,
                    ardia_win::kRunsDownload, ardia_win::kAnswersForm,
                    ardia_win::kUnsavedAfterUse}) {
      own_reasons = {own};
      World both({R::kUserEdits});
      assert((both.Ask(method) == std::vector<int>{own, typed}));
      assert(both.discarding.discarded.empty());

      World only_own({});
      assert((only_own.Ask(method) == std::vector<int>{own}));
      assert(only_own.discarding.discarded.empty());

      World soft({R::kNotificationsEnabled});
      assert((soft.Ask(method) == std::vector<int>{own, notifications}));
      assert(soft.discarding.discarded.empty());
    }
    own_reasons.clear();
    World only_typed({R::kUserEdits});
    assert((only_typed.Ask(method) == std::vector<int>{typed}));
    assert(only_typed.discarding.discarded.empty());

    World free({});
    assert(free.Ask(method).empty());
    assert(free.discarding.discarded.size() == 1);
  }

  own_reasons = {ardia_win::kLiveConnection};
  World other({R::kUserEdits});
  assert((other.Ask("discard") ==
          std::vector<int>{ardia_win::kLiveConnection, static_cast<int>(R::kOptedOut)}));
  std::puts("windows kept awake scenarios passed");
}
