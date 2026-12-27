#include <cassert>
#include <cstdio>
#include <functional>
#include <string>
#include <vector>

#include "ardia/linux/ac_linux_kept_awake.h"
#include "chrome/browser/performance_manager/policies/discard_eligibility_policy.h"
#include "chrome/browser/performance_manager/policies/page_discarding_helper.h"
#include "components/download/public/common/download_item.h"
#include "components/performance_manager/public/graph/frame_node.h"
#include "components/performance_manager/public/performance_manager.h"
#include "content/public/browser/web_contents.h"

namespace performance_manager::policies {
bool (*g_ardia_keeps_page)(const PageNode* page_node) = nullptr;
bool (*g_ardia_memory_saver_keeps_page)(const PageNode* page_node) = nullptr;
}

namespace policies = performance_manager::policies;
using performance_manager::PerformanceManager;

namespace {

struct World {
  content::WebContents contents;
  content::RenderFrameHost main;
  content::RenderFrameHost embedded;
  content::NavigationEntry entry;
  content::DownloadManager downloads;
  content::BrowserContext context;
  download::DownloadItem item;
  performance_manager::Graph graph;
  performance_manager::PageNode page;
  performance_manager::FrameNode main_node;
  performance_manager::FrameNode embedded_node;
  policies::DiscardEligibilityPolicy eligibility;
  policies::PageDiscardingHelper discarding;

  World() {
    main.children = {&embedded};
    contents.main = &main;
    contents.context = &context;
    contents.controller.entry = &entry;
    context.manager = &downloads;
    downloads.items = {&item};
    item.contents = &contents;
    main_node.children = {&embedded_node};
    page.mains = {&main_node};
    page.graph = &graph;
    page.web_contents = &contents;
    policies::g_ardia_keeps_page = nullptr;
    policies::g_ardia_memory_saver_keeps_page = nullptr;
    graph.eligibility = &eligibility;
    graph.discarding = &discarding;
    PerformanceManager::available = true;
    PerformanceManager::contents = &contents;
    PerformanceManager::page = &page;
  }
};

std::vector<int> Codes(const base::ListValue& list) {
  std::vector<int> codes;
  for (size_t index = 0; index < list.size(); ++index) {
    codes.push_back(list[index].GetInt());
  }
  return codes;
}

std::vector<int> AskIfHidden(World& world) {
  return Codes(ardia::desktop::SleepDesktopTabIfHidden(
      &world.contents, 60,
      ardiacore::LinuxTabKeptAwakeCodesNow(&world.contents)));
}

std::vector<int> AskIfUnused(World& world) {
  return Codes(ardia::desktop::SleepDesktopTabIfUnused(
      &world.contents, 60,
      ardiacore::LinuxTabKeptAwakeCodesNow(&world.contents)));
}

struct Reason {
  const char* name;
  int code;
  std::function<void(World&, bool)> set;
};

const std::vector<Reason> kReasons = {
    {"a page that came from sending a form", 100,
     [](World& w, bool on) { w.entry.post = on; }},
    {"a used page that warns before leaving", 101,
     [](World& w, bool on) {
       w.main_node.used = true;
       w.contents.before_unload = on;
     }},
    {"a page that warns before leaving, used in an embedded page", 101,
     [](World& w, bool on) {
       w.contents.before_unload = true;
       w.embedded_node.used = on;
     }},
    {"a running download", 102,
     [](World& w, bool on) {
       w.item.state = on ? download::DownloadItem::IN_PROGRESS
                         : download::DownloadItem::COMPLETE;
     }},
    {"the command line working in the tab", 103,
     [](World& w, bool on) { w.contents.held = on; }},
    {"a live connection", 106,
     [](World& w, bool on) { w.main.live_connection = on; }},
    {"a live connection in an embedded page", 106,
     [](World& w, bool on) { w.embedded.live_connection = on; }},
    {"a held web lock", 107,
     [](World& w, bool on) { w.main_node.web_lock = on; }},
    {"a web lock held by an embedded page", 107,
     [](World& w, bool on) { w.embedded_node.web_lock = on; }},
    {"a database lock others wait for", 108,
     [](World& w, bool on) { w.embedded_node.indexed_db_lock = on; }},
};

void EachReasonKeepsTheTabAwakeUntilItEnds() {
  for (const Reason& reason : kReasons) {
    for (auto ask : {AskIfHidden, AskIfUnused}) {
      World world;
      reason.set(world, true);
      const std::vector<int> kept = ask(world);
      if (kept != std::vector<int>{reason.code} ||
          !world.discarding.discarded.empty()) {
        std::printf("%s does not keep the tab awake\n", reason.name);
        assert(false);
      }
      reason.set(world, false);
      assert(ask(world).empty());
      assert(world.discarding.discarded.size() == 1);
    }
  }
}

void NoSoftKeepLetsAnUnusedTabSleepPastAReason() {
  using R = policies::CannotDiscardReason;
  for (const Reason& reason : kReasons) {
    World world;
    world.eligibility.result = policies::CanDiscardResult::kProtected;
    world.eligibility.reasons = {R::kNotificationsEnabled};
    reason.set(world, true);
    assert(AskIfUnused(world) ==
           (std::vector<int>{reason.code, static_cast<int>(
                                              R::kNotificationsEnabled)}));
    assert(world.discarding.discarded.empty());
  }
}

void ALeaveWarningNobodyCouldHaveNeededLetsTheTabSleep() {
  World untouched;
  untouched.contents.before_unload = true;
  assert(AskIfHidden(untouched).empty());
  World used;
  used.main_node.used = true;
  assert(AskIfHidden(used).empty());
}

void ALeaveWarningKeepsTheTabWhenItsUseIsUnknown() {
  World world;
  world.contents.before_unload = true;
  PerformanceManager::available = false;
  assert(ardiacore::LinuxTabKeptAwakeCodesNow(&world.contents) ==
         std::vector<int>{101});
  PerformanceManager::available = true;
  PerformanceManager::page = nullptr;
  assert(ardiacore::LinuxTabKeptAwakeCodesNow(&world.contents) ==
         std::vector<int>{101});
}

using DiscardReason = policies::DiscardEligibilityPolicy::DiscardReason;

bool ChromeMayDiscard(World& world, DiscardReason reason) {
  return world.eligibility.CanDiscardWithCustomRecentVisibilityWindow(
             &world.page, reason, base::Seconds(0)) ==
         policies::CanDiscardResult::kEligible;
}

void ExpectChromesOwnDiscards(World& world, bool allowed, const char* name) {
  bool right =
      ChromeMayDiscard(world, DiscardReason::EXTERNAL) &&
      policies::g_ardia_memory_saver_keeps_page(&world.page) != allowed;
  for (DiscardReason reason :
       {DiscardReason::URGENT, DiscardReason::PROACTIVE,
        DiscardReason::SUGGESTED, DiscardReason::FROZEN_WITH_GROWING_MEMORY}) {
    right = right && ChromeMayDiscard(world, reason) == allowed;
  }
  if (!right) {
    std::printf("%s: wrong answer to Chrome's own discards\n", name);
    assert(false);
  }
}

void ChromesOwnDiscardsSpareAPageUntilItsReasonEnds() {
  for (const Reason& reason : kReasons) {
    World world;
    ardiacore::AskBeforeLinuxDiscards();
    reason.set(world, true);
    ExpectChromesOwnDiscards(world, false, reason.name);
    reason.set(world, false);
    ExpectChromesOwnDiscards(world, true, reason.name);
  }
  World call;
  ardiacore::AskBeforeLinuxDiscards();
  call.page.uses_web_rtc = true;
  ExpectChromesOwnDiscards(call, false, "a WebRTC call");
  call.page.uses_web_rtc = false;
  ExpectChromesOwnDiscards(call, true, "a WebRTC call");
}

void APageWhoseContentsAreGoneCanBeDiscarded() {
  World world;
  ardiacore::AskBeforeLinuxDiscards();
  world.entry.post = true;
  world.page.web_contents = nullptr;
  ExpectChromesOwnDiscards(world, true, "a page without contents");
}

void SleepQuestionsStillHearChromesOwnReasons() {
  using R = policies::CannotDiscardReason;
  for (const char* method : {"sleepIfHidden", "sleepIfUnused"}) {
    for (const Reason& reason : kReasons) {
      World world;
      ardiacore::AskBeforeLinuxDiscards();
      world.eligibility.result = policies::CanDiscardResult::kProtected;
      world.eligibility.reasons = {R::kFormInteractions};
      reason.set(world, true);
      {
        ardiacore::LinuxKeepsPausedForSleepQuestion chrome_reasons_only(method);
        const std::vector<int> both{reason.code,
                                    static_cast<int>(R::kFormInteractions)};
        assert(AskIfHidden(world) == both && AskIfUnused(world) == both);
      }
      world.eligibility.result = policies::CanDiscardResult::kEligible;
      assert(!ChromeMayDiscard(world, DiscardReason::PROACTIVE));
    }
  }
  World world;
  ardiacore::AskBeforeLinuxDiscards();
  world.entry.post = true;
  ardiacore::LinuxKeepsPausedForSleepQuestion not_paused("discard");
  assert(!ChromeMayDiscard(world, DiscardReason::PROACTIVE));
}

void AnotherTabsDownloadKeepsNothing() {
  World world;
  content::WebContents other;
  world.item.state = download::DownloadItem::IN_PROGRESS;
  world.item.contents = &other;
  assert(AskIfHidden(world).empty());
}

void APageWithoutAnythingToAskIsNeverKept() {
  assert(ardiacore::LinuxTabKeptAwakeCodesNow(nullptr).empty());
  World world;
  world.contents.before_unload = true;
  world.contents.discarded = true;
  assert(ardiacore::LinuxTabKeptAwakeCodesNow(&world.contents).empty());
  World bare;
  bare.contents.controller.entry = nullptr;
  bare.context.manager = nullptr;
  bare.main_node.web_lock = true;
  PerformanceManager::available = false;
  assert(ardiacore::LinuxTabKeptAwakeCodesNow(&bare.contents).empty());
  PerformanceManager::available = true;
  PerformanceManager::page = nullptr;
  assert(ardiacore::LinuxTabKeptAwakeCodesNow(&bare.contents).empty());
}

}

int main() {
  EachReasonKeepsTheTabAwakeUntilItEnds();
  NoSoftKeepLetsAnUnusedTabSleepPastAReason();
  ALeaveWarningNobodyCouldHaveNeededLetsTheTabSleep();
  ALeaveWarningKeepsTheTabWhenItsUseIsUnknown();
  ChromesOwnDiscardsSpareAPageUntilItsReasonEnds();
  APageWhoseContentsAreGoneCanBeDiscarded();
  SleepQuestionsStillHearChromesOwnReasons();
  AnotherTabsDownloadKeepsNothing();
  APageWithoutAnythingToAskIsNeverKept();
  std::puts("kept awake scenarios passed");
}
