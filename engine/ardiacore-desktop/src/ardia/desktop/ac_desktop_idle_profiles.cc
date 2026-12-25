#include "ardia/desktop/ac_desktop_idle_profiles.h"

#include <algorithm>
#include <optional>
#include <set>
#include <string_view>
#include <utility>
#include <vector>

#include "ardia/desktop/ac_desktop_host_core.h"
#include "ardia/desktop/ac_desktop_leave_question.h"
#include "ardia/desktop/ac_desktop_tab_calls.h"
#include "ardia/desktop/ac_desktop_tab_observer.h"
#include "base/memory/weak_ptr.h"
#include "base/time/time.h"
#include "chrome/browser/ardia/ac_profile_deletion.h"
#include "chrome/browser/ardia/ac_tab_restore.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/download/download_core_service.h"
#include "chrome/browser/download/download_core_service_factory.h"
#include "chrome/browser/lifetime/browser_shutdown.h"
#include "chrome/browser/performance_manager/policies/cannot_discard_reason.h"
#include "chrome/browser/performance_manager/policies/discard_eligibility_policy.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/profiles/profile_manager.h"
#include "chrome/browser/ui/browser.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/browser_window/public/global_browser_collection.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "chrome/browser/ui/unload_controller.h"
#include "components/performance_manager/public/graph/graph.h"
#include "components/performance_manager/public/graph/page_node.h"
#include "components/performance_manager/public/performance_manager.h"
#include "content/public/browser/web_contents.h"

namespace ardia::desktop {

namespace {

namespace policies = performance_manager::policies;

std::optional<std::string> HeldOpenBy(Profile* profile,
                                      const DesktopIdleProfileHooks& hooks) {
  if (!profile || !profile->IsRegularProfile() || profile->ShutdownStarted() ||
      browser_shutdown::IsTryingToQuit() ||
      IsProfileDeletionPending(profile->GetPath()) ||
      profile->GetBaseName() == ProfileManager::GetInitialProfileDir()) {
    return "profile";
  }
  if (profile->HasAnyOffTheRecordProfile()) {
    return "private";
  }
  DownloadCoreService* downloads =
      DownloadCoreServiceFactory::GetForBrowserContext(profile);
  if (downloads && downloads->BlockingShutdownCount() > 0) {
    return "download";
  }
  if (hooks.shows_extension_view.Run(profile)) {
    return "window";
  }
  return std::nullopt;
}

std::optional<std::string> PagesOf(Profile* profile,
                                   const DesktopIdleProfileHooks& hooks,
                                   std::vector<content::WebContents*>& pages) {
  if (std::optional<std::string> held = HeldOpenBy(profile, hooks)) {
    return held;
  }
  bool in_use = false;
  GlobalBrowserCollection::GetInstance()->ForEach(
      [&](BrowserWindowInterface* browser) {
        if (browser->GetProfile() != profile) {
          return true;
        }
        if (static_cast<Browser*>(browser)->IsDeleteScheduled() ||
            UnloadController::From(browser)->is_attempting_to_close_browser()) {
          return true;
        }
        if (!hooks.hidden_page.Run(browser)) {
          in_use = true;
          return false;
        }
        TabStripModel* model = browser->GetTabStripModel();
        for (int index = 0; index < model->count(); ++index) {
          pages.push_back(model->GetWebContentsAt(index));
        }
        return true;
      });
  if (in_use) {
    return "window";
  }
  return std::nullopt;
}

bool CanSleep(content::WebContents* contents) {
  using performance_manager::PerformanceManager;
  DesktopTabObserver* observer = DesktopTabObserver::FromWebContents(contents);
  if (!observer || observer->closing_after_unload() ||
      DesktopLeaveQuestion::Asking(contents)) {
    return false;
  }
  if (contents->WasDiscarded()) {
    return true;
  }
  if (contents->NeedToFireBeforeUnload() || !PerformanceManager::IsAvailable()) {
    return false;
  }
  base::WeakPtr<performance_manager::PageNode> page =
      PerformanceManager::GetPrimaryPageNodeForWebContents(contents);
  auto* eligibility =
      page ? policies::DiscardEligibilityPolicy::GetFromGraph(page->GetGraph())
           : nullptr;
  if (!eligibility) {
    return false;
  }
  std::vector<policies::CannotDiscardReason> kept_by;
  if (eligibility->CanDiscardWithCustomRecentVisibilityWindow(
          page.get(),
          policies::DiscardEligibilityPolicy::DiscardReason::PROACTIVE,
          base::TimeDelta(),
          &kept_by) == policies::CanDiscardResult::kEligible) {
    return true;
  }
  return !kept_by.empty() &&
         std::ranges::all_of(kept_by, [](policies::CannotDiscardReason kept) {
           return kept == policies::CannotDiscardReason::kActiveTab;
         });
}

std::optional<std::string> SleepIdleDesktopProfile(
    Profile* profile,
    const std::vector<std::string>& hosted_tabs,
    const DesktopIdleProfileHooks& hooks) {
  std::vector<content::WebContents*> pages;
  if (std::optional<std::string> held = PagesOf(profile, hooks, pages)) {
    return held;
  }
  std::set<content::WebContents*> hosted;
  for (const std::string& key : hosted_tabs) {
    if (content::WebContents* contents = hooks.find_tab.Run(key)) {
      hosted.insert(contents);
    }
  }
  for (content::WebContents* page : pages) {
    if (!hosted.contains(page)) {
      return "tab";
    }
    if (!CanKeepTabHistory(page)) {
      return "history";
    }
    if (!CanSleep(page)) {
      return "page";
    }
  }
  bool settling = false;
  for (content::WebContents* page : pages) {
    settling |= !page->WasDiscarded();
    if (std::string_view(DiscardDesktopTab(page)) == "refused") {
      return "page";
    }
    settling |= !KeepTabHistory(page);
  }
  return settling ? std::optional<std::string>("sleeping") : std::nullopt;
}

std::string UnloadIdleDesktopProfile(Profile* profile,
                                     const DesktopIdleProfileHooks& hooks) {
  std::vector<content::WebContents*> pages;
  if (PagesOf(profile, hooks, pages) || !pages.empty()) {
    return "busy";
  }
  base::WeakPtr<Profile> weak = profile->GetWeakPtr();
  hooks.close_pages.Run(profile);
  if (weak && !weak->ShutdownStarted()) {
    g_browser_process->profile_manager()->ClearFirstBrowserWindowKeepAlive(
        weak.get());
  }
  return !weak || weak->ShutdownStarted() ? "released" : "pending";
}

}

base::DictValue SleepIdleProfileAnswer(Profile* profile,
                                       const base::DictValue& args,
                                       const DesktopIdleProfileHooks& hooks) {
  std::vector<std::string> tabs;
  if (const base::ListValue* listed = args.FindList("tabs")) {
    for (const base::Value& key : *listed) {
      if (key.is_string()) {
        tabs.push_back(key.GetString());
      }
    }
  }
  std::optional<std::string> held =
      SleepIdleDesktopProfile(profile, tabs, hooks);
  base::DictValue answer;
  answer.Set("heldBy", held ? base::Value(std::move(*held)) : base::Value());
  return answer;
}

base::DictValue UnloadIdleProfileAnswer(Profile* profile,
                                        const DesktopIdleProfileHooks& hooks) {
  base::DictValue answer;
  answer.Set("outcome", profile ? UnloadIdleDesktopProfile(profile, hooks)
                                : std::string("released"));
  return answer;
}

bool UnloadDesktopTabKeepingHistory(content::WebContents* contents) {
  if (!contents->WasDiscarded() || browser_shutdown::IsTryingToQuit()) {
    return false;
  }
  Browser* browser = DesktopHostCore::BrowserOf(contents);
  DesktopTabObserver* observer = DesktopTabObserver::FromWebContents(contents);
  if (!browser || !observer || observer->closing_after_unload() ||
      UnloadController::From(browser)->is_attempting_to_close_browser()) {
    return false;
  }
  TabStripModel* model = browser->GetTabStripModel();
  const int index = model->GetIndexOfWebContents(contents);
  if (index == TabStripModel::kNoTab || !KeepTabHistoryWhenClosed(contents)) {
    return false;
  }
  observer->set_closed_by_host();
  model->DetachAndDeleteWebContentsAt(index);
  return true;
}

}
