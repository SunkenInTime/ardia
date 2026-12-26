#include "ardia/desktop/ac_desktop_profile_unloading.h"

#include <algorithm>
#include <memory>
#include <set>
#include <utility>
#include <vector>

#include "ardia/desktop/ac_desktop_engine_api.h"
#include "ardia/desktop/ac_desktop_page_in_use.h"
#include "ardia/desktop/ac_desktop_profile_ops.h"
#include "ardia/desktop/ac_desktop_tab_observer.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "base/scoped_observation.h"
#include "base/supports_user_data.h"
#include "base/time/time.h"
#include "base/types/expected.h"
#include "chrome/browser/ardia/ac_profile_deletion.h"
#include "chrome/browser/ardia/ac_tab_restore.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/download/download_core_service.h"
#include "chrome/browser/download/download_core_service_factory.h"
#include "chrome/browser/lifetime/browser_shutdown.h"
#include "chrome/browser/performance_manager/policies/cannot_discard_reason.h"
#include "chrome/browser/performance_manager/policies/discard_eligibility_policy.h"
#include "chrome/browser/profiles/keep_alive/profile_keep_alive_types.h"
#include "chrome/browser/profiles/keep_alive/scoped_profile_keep_alive.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/profiles/profile_manager.h"
#include "chrome/browser/profiles/profile_manager_observer.h"
#include "chrome/browser/profiles/profile_observer.h"
#include "chrome/browser/resource_coordinator/lifecycle_unit_state.mojom.h"
#include "chrome/browser/resource_coordinator/tab_lifecycle_unit_external.h"
#include "chrome/browser/ui/browser.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/browser_window/public/global_browser_collection.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "chrome/browser/ui/unload_controller.h"
#include "components/download/public/common/download_item.h"
#include "components/performance_manager/public/graph/graph.h"
#include "components/performance_manager/public/graph/page_node.h"
#include "components/performance_manager/public/performance_manager.h"
#include "content/public/browser/download_manager.h"
#include "content/public/browser/service_worker_external_request_timeout_type.h"
#include "content/public/browser/visibility.h"
#include "content/public/browser/web_contents.h"
#include "extensions/browser/activity.h"
#include "extensions/browser/extension_registry.h"
#include "extensions/browser/process_manager.h"
#include "extensions/common/extension.h"
#include "extensions/common/mojom/api_permission_id.mojom-shared.h"
#include "extensions/common/permissions/permissions_data.h"

namespace ardia::desktop {

namespace {

ProfileManager* LoadedProfiles() {
  return g_browser_process ? g_browser_process->profile_manager() : nullptr;
}

class LeavingProfile : public base::SupportsUserData::Data,
                       public ProfileObserver,
                       public ProfileManagerObserver {
 public:
  explicit LeavingProfile(Profile* profile) : profile_(profile) {
    observation_.Observe(profile);
  }
  LeavingProfile(const LeavingProfile&) = delete;
  LeavingProfile& operator=(const LeavingProfile&) = delete;
  ~LeavingProfile() override = default;

  static LeavingProfile* Of(Profile* profile) {
    return static_cast<LeavingProfile*>(profile->GetUserData(Key()));
  }

  static LeavingProfile* For(Profile* profile) {
    if (LeavingProfile* existing = Of(profile)) {
      return existing;
    }
    auto created = std::make_unique<LeavingProfile>(profile);
    LeavingProfile* leaving = created.get();
    profile->SetUserData(Key(), std::move(created));
    return leaving;
  }

  void Leave() {
    Release();
    leaving_ = true;
  }

  void Release() {
    manager_observation_.Reset();
    until_a_window_opens_.reset();
  }

  void KeepUntilAWindowOpens() {
    ProfileManager* manager = LoadedProfiles();
    if (!leaving_ || !manager) {
      return;
    }
    leaving_ = false;
    until_a_window_opens_ = ScopedProfileKeepAlive::TryAcquire(
        profile_, ProfileKeepAliveOrigin::kBrowserWindow);
    if (until_a_window_opens_) {
      manager_observation_.Observe(manager);
    }
  }

  void OnProfileWillBeDestroyed(Profile* profile) override {
    observation_.Reset();
    Release();
  }

  void OnKeepAliveAdded(const Profile* profile,
                        ProfileKeepAliveOrigin origin) override {
    if (profile == profile_ &&
        origin == ProfileKeepAliveOrigin::kBrowserWindow) {
      Release();
    }
  }

  void OnProfileMarkedForPermanentDeletion(Profile* profile) override {
    if (profile == profile_) {
      Release();
    }
  }

  void OnProfileManagerDestroying() override { Release(); }

 private:
  static const void* Key() {
    static const int key = 0;
    return &key;
  }

  const raw_ptr<Profile> profile_;
  bool leaving_ = false;
  std::unique_ptr<ScopedProfileKeepAlive> until_a_window_opens_;
  base::ScopedObservation<Profile, ProfileObserver> observation_{this};
  base::ScopedObservation<ProfileManager, ProfileManagerObserver>
      manager_observation_{this};
};

bool RunsDownload(Profile* profile) {
  DownloadCoreService* downloads =
      DownloadCoreServiceFactory::GetForBrowserContext(profile);
  if (!downloads || !downloads->HasCreatedDownloadManager()) {
    return false;
  }
  content::DownloadManager::DownloadVector items;
  profile->GetDownloadManager()->GetAllDownloads(&items);
  return std::ranges::any_of(items, [](const download::DownloadItem* item) {
    return item->GetState() == download::DownloadItem::IN_PROGRESS;
  });
}

bool UsesNativeMessaging(Profile* profile) {
  auto* registry = extensions::ExtensionRegistry::Get(profile);
  auto* processes = extensions::ProcessManager::Get(profile);
  if (!registry || !processes) {
    return false;
  }
  return std::ranges::any_of(
      registry->enabled_extensions(), [&](const auto& extension) {
        const bool worker_holds_a_port = std::ranges::any_of(
            processes->GetServiceWorkerKeepaliveDataForRecords(extension->id()),
            [](const auto& held) {
              return held.activity_type ==
                         extensions::Activity::MESSAGE_PORT &&
                     held.timeout_type ==
                         content::ServiceWorkerExternalRequestTimeoutType::
                             kDoesNotTimeout;
            });
        return worker_holds_a_port ||
               (processes->GetBackgroundHostForExtension(extension->id()) &&
                extension->permissions_data()->HasAPIPermission(
                    extensions::mojom::APIPermissionID::kNativeMessaging));
      });
}

bool Discard(content::WebContents* contents) {
  auto* unit = resource_coordinator::TabLifecycleUnitExternal::FromWebContents(
      contents);
  return unit &&
         unit->DiscardTab(::mojom::LifecycleUnitDiscardReason::EXTERNAL) &&
         contents->WasDiscarded();
}

using IdleBrowsers = std::vector<base::WeakPtr<BrowserWindowInterface>>;

struct IdleProfile {
  IdleBrowsers browsers;
  std::vector<content::WebContents*> pages;
};

base::expected<IdleProfile, std::string> IdleProfileOf(
    Profile* profile,
    const DesktopIdleProfileHooks& hooks) {
  if (std::optional<std::string> held = DesktopProfileHeldOpenBy(profile)) {
    return base::unexpected(std::move(*held));
  }
  if (hooks.shows_extension_view.Run(profile)) {
    return base::unexpected("window");
  }
  IdleProfile idle;
  bool in_use = false;
  GlobalBrowserCollection::GetInstance()->ForEach(
      [&](BrowserWindowInterface* window) {
        if (window->GetProfile() != profile || window->IsDeleteScheduled()) {
          return true;
        }
        Browser* browser = static_cast<Browser*>(window);
        TabStripModel* model = window->GetTabStripModel();
        const bool closing =
            UnloadController::From(window)->is_attempting_to_close_browser();
        if (closing && model->empty()) {
          return true;
        }
        if (closing || !hooks.hosts_without_showing.Run(browser)) {
          in_use = true;
          return false;
        }
        for (int index = 0; index < model->count(); ++index) {
          idle.pages.push_back(model->GetWebContentsAt(index));
        }
        idle.browsers.push_back(window->GetWeakPtr());
        return true;
      });
  if (in_use) {
    return base::unexpected("window");
  }
  return idle;
}

std::optional<base::FilePath> RegularProfilePath(
    const base::DictValue& args,
    const DesktopIdleProfileHooks& hooks) {
  const std::optional<ParsedDesktopProfile> parsed =
      ParseDesktopProfile(StringArg(args, "profile"), hooks.profile_directory);
  ProfileManager* manager = LoadedProfiles();
  if (!parsed || parsed->off_the_record || !manager) {
    return std::nullopt;
  }
  return DesktopProfilePath(manager, *parsed);
}

std::optional<std::string> SleepIdleProfile(
    const base::DictValue& args,
    const DesktopIdleProfileHooks& hooks) {
  const std::optional<base::FilePath> path = RegularProfilePath(args, hooks);
  Profile* profile =
      path ? LoadedProfiles()->GetProfileByPath(*path) : nullptr;
  if (!profile) {
    return "profile";
  }
  std::set<content::WebContents*> hosted;
  if (const base::ListValue* keys = args.FindList("tabs")) {
    for (const base::Value& key : *keys) {
      if (content::WebContents* tab =
              key.is_string() ? hooks.find_tab.Run(key.GetString()) : nullptr) {
        hosted.insert(tab);
      }
    }
  }
  const auto idle = IdleProfileOf(profile, hooks);
  if (!idle.has_value()) {
    return idle.error();
  }
  for (content::WebContents* page : idle->pages) {
    if (!hosted.contains(page)) {
      return "tab";
    }
    if (!ardia::CanKeepTabHistory(page)) {
      return "history";
    }
    if (page->GetVisibility() != content::Visibility::HIDDEN) {
      page->WasHidden();
    }
    if (!hooks.kept_awake.Run(page).empty() ||
        !DesktopTabSleepsOrCanSleep(page, false)) {
      return "page";
    }
  }
  bool settling = false;
  for (content::WebContents* page : idle->pages) {
    settling |= !page->WasDiscarded();
    if (!DesktopTabSleepsOrCanSleep(page, true)) {
      return "page";
    }
    settling |= !ardia::KeepTabHistory(page);
  }
  return settling ? std::optional<std::string>("sleeping") : std::nullopt;
}

std::string UnloadIdleProfile(const base::DictValue& args,
                              const DesktopIdleProfileHooks& hooks) {
  const std::optional<base::FilePath> path = RegularProfilePath(args, hooks);
  if (!path) {
    return "busy";
  }
  Profile* profile = LoadedProfiles()->GetProfileByPath(*path);
  if (!profile) {
    return "released";
  }
  const auto idle = IdleProfileOf(profile, hooks);
  if (!idle.has_value() || !idle->pages.empty()) {
    return "busy";
  }
  hooks.forget_profile.Run(profile);
  for (const base::WeakPtr<BrowserWindowInterface>& window : idle->browsers) {
    if (window) {
      hooks.close_browser.Run(static_cast<Browser*>(window.get()));
    }
  }
  return ReleaseDesktopIdleProfile(profile);
}

}

bool DesktopTabSleepsOrCanSleep(content::WebContents* contents, bool sleep) {
  namespace policies = performance_manager::policies;
  using performance_manager::PerformanceManager;
  if (!contents) {
    return false;
  }
  DesktopTabObserver* observer = DesktopTabObserver::FromWebContents(contents);
  if (observer && observer->closing_after_unload()) {
    return false;
  }
  if (contents->WasDiscarded()) {
    return true;
  }
  if (contents->NeedToFireBeforeUnload() || PageAnswersForm(contents) ||
      !PerformanceManager::IsAvailable()) {
    return false;
  }
  base::WeakPtr<performance_manager::PageNode> page =
      PerformanceManager::GetPrimaryPageNodeForWebContents(contents);
  if (!page || page->UsesWebRTC()) {
    return false;
  }
  auto* eligibility =
      policies::DiscardEligibilityPolicy::GetFromGraph(page->GetGraph());
  if (!eligibility) {
    return false;
  }
  std::vector<policies::CannotDiscardReason> kept_by;
  const bool eligible =
      eligibility->CanDiscardWithCustomRecentVisibilityWindow(
          page.get(),
          policies::DiscardEligibilityPolicy::DiscardReason::PROACTIVE,
          base::TimeDelta(), &kept_by) == policies::CanDiscardResult::kEligible;
  const bool unused_new_tab = observer && observer->OnlyShowedOpeningBlank();
  const bool only_harmless_reasons =
      !kept_by.empty() &&
      std::ranges::all_of(kept_by, [&](policies::CannotDiscardReason kept) {
        return kept == policies::CannotDiscardReason::kActiveTab ||
               (unused_new_tab &&
                kept == policies::CannotDiscardReason::kNotWebOrInternal);
      });
  if (!eligible && !only_harmless_reasons) {
    return false;
  }
  return !sleep || Discard(contents);
}

std::optional<std::string> DesktopProfileHeldOpenBy(Profile* profile) {
  if (!profile || !profile->IsRegularProfile() || profile->ShutdownStarted() ||
      browser_shutdown::IsTryingToQuit() ||
      ardia::IsProfileDeletionPending(profile->GetPath()) ||
      profile->GetBaseName() == ProfileManager::GetInitialProfileDir()) {
    return "profile";
  }
  if (profile->HasAnyOffTheRecordProfile()) {
    return "private";
  }
  if (RunsDownload(profile)) {
    return "download";
  }
  if (UsesNativeMessaging(profile)) {
    return "nativeMessaging";
  }
  return std::nullopt;
}

std::string ReleaseDesktopIdleProfile(Profile* profile) {
  ProfileManager* manager = LoadedProfiles();
  if (!manager || !profile || profile->ShutdownStarted()) {
    return "released";
  }
  base::WeakPtr<Profile> leaving = profile->GetWeakPtr();
  LeavingProfile::For(profile)->Leave();
  manager->ClearFirstBrowserWindowKeepAlive(profile);
  return !leaving || leaving->ShutdownStarted() ? "released" : "pending";
}

void KeepLeavingDesktopProfile(Profile* profile) {
  if (LeavingProfile* leaving = profile ? LeavingProfile::Of(profile)
                                        : nullptr) {
    leaving->KeepUntilAWindowOpens();
  }
}

std::optional<base::Value> DispatchDesktopIdleProfileOp(
    const base::DictValue& args,
    const DesktopIdleProfileHooks& hooks) {
  const std::string op = StringArg(args, "op");
  if (op == "sleepIdleProfile") {
    std::optional<std::string> held = SleepIdleProfile(args, hooks);
    return held ? base::Value(std::move(*held)) : base::Value();
  }
  if (op == "unloadIdleProfile") {
    return base::Value(UnloadIdleProfile(args, hooks));
  }
  return std::nullopt;
}

}
