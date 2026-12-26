#ifndef ARDIA_TESTS_PROFILE_UNLOADING_WORLD_H_
#define ARDIA_TESTS_PROFILE_UNLOADING_WORLD_H_

#include <algorithm>
#include <cassert>
#include <functional>
#include <map>
#include <memory>
#include <optional>
#include <set>
#include <string>
#include <string_view>
#include <utility>
#include <variant>
#include <vector>

#include "base/auto_reset.h"
#include "base/files/file_path.h"
#include "base/functional/bind.h"
#include "base/functional/callback.h"
#include "base/location.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/scoped_observation.h"
#include "base/task/single_thread_task_runner.h"
#include "base/time/time.h"
#include "base/values.h"

namespace base {
class SupportsUserData {
 public:
  struct Data {
    virtual ~Data() = default;
  };
  void SetUserData(const void* key, std::unique_ptr<Data> data) { data_[key] = std::move(data); }
  Data* GetUserData(const void* key) const {
    auto found = data_.find(key);
    return found == data_.end() ? nullptr : found->second.get();
  }

 private:
  std::map<const void*, std::unique_ptr<Data>> data_;
};
template <typename E>
struct unexpected {
  explicit unexpected(E e) : error(std::move(e)) {}
  E error;
};
template <typename T, typename E>
class expected {
 public:
  expected(T value) : held_(std::in_place_index<0>, std::move(value)) {}
  template <typename G>
  expected(unexpected<G> held) : held_(std::in_place_index<1>, std::move(held.error)) {}
  bool has_value() const { return held_.index() == 0; }
  const T* operator->() const { return &std::get<0>(held_); }
  const E& error() const { return std::get<1>(held_); }

 private:
  std::variant<T, E> held_;
};
}

enum class ProfileKeepAliveOrigin { kWaitingForFirstBrowserWindow, kBrowserWindow, kBackgroundMode };

namespace download {
struct DownloadItem {
  enum State { IN_PROGRESS, COMPLETE, INTERRUPTED };
  State GetState() const { return state; }
  State state = IN_PROGRESS;
};
}

namespace content {
struct DownloadManager {
  using DownloadVector = std::vector<download::DownloadItem*>;
  void GetAllDownloads(DownloadVector* out) { *out = items; }
  DownloadVector items;
};
}

class ProfileObserver {
 public:
  virtual ~ProfileObserver() = default;
  virtual void OnProfileWillBeDestroyed(class Profile*) {}
};

class Profile : public base::SupportsUserData {
 public:
  explicit Profile(std::string path) : path_(std::move(path)) {}
  ~Profile() {
    if (!shutdown_) WillBeDestroyed();
  }
  void AddObserver(ProfileObserver* o) { observers_.insert(o); }
  void RemoveObserver(ProfileObserver* o) { observers_.erase(o); }
  void WillBeDestroyed() {
    shutdown_ = true;
    for (ProfileObserver* o : std::set(observers_)) o->OnProfileWillBeDestroyed(this);
  }
  const base::FilePath& GetPath() const { return path_; }
  base::FilePath GetBaseName() const { return path_.BaseName(); }
  bool IsRegularProfile() const { return regular; }
  bool ShutdownStarted() const { return shutdown_; }
  bool HasAnyOffTheRecordProfile() const { return private_open; }
  Profile* GetPrimaryOTRProfile(bool) { return nullptr; }
  content::DownloadManager* GetDownloadManager() { return &downloads; }
  base::WeakPtr<Profile> GetWeakPtr() { return weak_.GetWeakPtr(); }
  bool regular = true;
  bool private_open = false;
  content::DownloadManager downloads;

 private:
  base::FilePath path_;
  bool shutdown_ = false;
  std::set<ProfileObserver*> observers_;
  base::WeakPtrFactory<Profile> weak_{this};
};

class ProfileManagerObserver {
 public:
  virtual ~ProfileManagerObserver() = default;
  virtual void OnKeepAliveAdded(const Profile*, ProfileKeepAliveOrigin) {}
  virtual void OnProfileMarkedForPermanentDeletion(Profile*) {}
  virtual void OnProfileManagerDestroying() {}
};

class ProfileManager {
 public:
  using Origin = ProfileKeepAliveOrigin;
  static base::FilePath GetInitialProfileDir() { return base::FilePath("Default"); }
  base::FilePath user_data_dir() const { return base::FilePath("/profiles"); }
  Profile* Load(const std::string& folder) {
    auto& loaded = loaded_[base::FilePath("/profiles/" + folder)];
    loaded.profile = std::make_unique<Profile>("/profiles/" + folder);
    loaded.held[Origin::kWaitingForFirstBrowserWindow] = 1;
    ++loads;
    return loaded.profile.get();
  }
  Profile* GetProfileByPath(const base::FilePath& path) {
    auto found = loaded_.find(path);
    return found == loaded_.end() ? nullptr : found->second.profile.get();
  }
  void AddObserver(ProfileManagerObserver* o) { observers_.insert(o); }
  void RemoveObserver(ProfileManagerObserver* o) { observers_.erase(o); }
  bool AddKeepAlive(Profile* profile, Origin origin) {
    auto found = loaded_.find(profile->GetPath());
    if (found == loaded_.end() || found->second.profile.get() != profile) return false;
    ++found->second.held[origin];
    for (ProfileManagerObserver* o : std::set(observers_)) o->OnKeepAliveAdded(profile, origin);
    if (origin == Origin::kBrowserWindow) ClearFirstBrowserWindowKeepAlive(profile);
    return true;
  }
  void RemoveKeepAlive(Profile* profile, Origin origin) {
    --loaded_.at(profile->GetPath()).held[origin];
    UnloadIfUnheld(profile);
  }
  void ClearFirstBrowserWindowKeepAlive(Profile* profile) {
    loaded_.at(profile->GetPath()).held[Origin::kWaitingForFirstBrowserWindow] = 0;
    UnloadIfUnheld(profile);
  }
  void MarkForDeletion(Profile* profile) {
    for (ProfileManagerObserver* o : std::set(observers_)) o->OnProfileMarkedForPermanentDeletion(profile);
  }
  void WhenDestroyed(const base::FilePath& path, base::OnceClosure ended) {
    for (const auto& profile : ending) {
      if (profile->GetPath().value() == path.value()) return waiting_.push_back(std::move(ended));
    }
    std::move(ended).Run();
  }
  void FinishDestroying() {
    ending.clear();
    for (base::OnceClosure& ended : std::exchange(waiting_, {})) std::move(ended).Run();
  }
  void DestroyWhileHeld(Profile* profile) { loaded_.erase(profile->GetPath()); }
  ~ProfileManager() {
    for (ProfileManagerObserver* o : std::set(observers_)) o->OnProfileManagerDestroying();
    assert(observers_.empty());
  }
  int loads = 0;
  std::vector<std::unique_ptr<Profile>> ending;

 private:
  struct Loaded {
    std::unique_ptr<Profile> profile;
    std::map<Origin, int> held;
  };
  void UnloadIfUnheld(Profile* profile) {
    auto found = loaded_.find(profile->GetPath());
    for (const auto& [origin, count] : found->second.held) {
      if (count > 0) return;
    }
    std::unique_ptr<Profile> gone = std::move(found->second.profile);
    loaded_.erase(found);
    gone->WillBeDestroyed();
    ending.push_back(std::move(gone));
  }
  std::vector<base::OnceClosure> waiting_;
  std::map<base::FilePath, Loaded> loaded_;
  std::set<ProfileManagerObserver*> observers_;
};

struct BrowserProcess {
  ProfileManager* profile_manager() { return manager.get(); }
  std::unique_ptr<ProfileManager> manager = std::make_unique<ProfileManager>();
};
inline BrowserProcess* g_browser_process = nullptr;

class ScopedProfileKeepAlive {
 public:
  static std::unique_ptr<ScopedProfileKeepAlive> TryAcquire(Profile* profile, ProfileKeepAliveOrigin origin) {
    if (!g_browser_process->profile_manager()->AddKeepAlive(profile, origin)) return nullptr;
    return std::unique_ptr<ScopedProfileKeepAlive>(new ScopedProfileKeepAlive(profile, origin));
  }
  ~ScopedProfileKeepAlive() {
    assert(profile_);
    base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
        0, base::BindOnce(
               [](base::WeakPtr<Profile> profile, ProfileKeepAliveOrigin origin) {
                 if (profile) g_browser_process->profile_manager()->RemoveKeepAlive(profile.get(), origin);
               },
               profile_, origin_));
  }

 private:
  ScopedProfileKeepAlive(Profile* profile, ProfileKeepAliveOrigin origin)
      : profile_(profile->GetWeakPtr()), origin_(origin) {}
  base::WeakPtr<Profile> profile_;
  ProfileKeepAliveOrigin origin_;
};

struct DownloadCoreService {
  bool HasCreatedDownloadManager() const { return true; }
};
struct DownloadCoreServiceFactory {
  static DownloadCoreService* GetForBrowserContext(Profile*) {
    static DownloadCoreService service;
    return &service;
  }
};

namespace browser_shutdown {
inline bool g_quitting = false;
inline bool IsTryingToQuit() { return g_quitting; }
inline bool HasShutdownStarted() { return false; }
}

namespace content {
enum class ServiceWorkerExternalRequestTimeoutType { kDefault, kDoesNotTimeout };
struct NavigationEntry {
  bool GetHasPostData() const { return posted; }
  bool posted = false;
};
struct NavigationController {
  NavigationEntry* GetLastCommittedEntry() { return &entry; }
  NavigationEntry entry;
};
enum class Visibility { HIDDEN, OCCLUDED, VISIBLE };
class WebContents {
 public:
  explicit WebContents(Profile* profile) : profile_(profile) {}
  Profile* GetBrowserContext() const { return profile_; }
  NavigationController& GetController() { return controller; }
  bool WasDiscarded() const { return discarded; }
  bool NeedToFireBeforeUnload() const { return before_unload; }
  Visibility GetVisibility() const {
    return std::ranges::count(kept_by, 4) > 0 ? Visibility::VISIBLE : Visibility::HIDDEN;
  }
  void WasHidden() { std::erase(kept_by, 4); }
  void UpdateWebContentsVisibility(Visibility visibility) {
    if (visibility == Visibility::HIDDEN && shown_once) WasHidden();
  }
  bool shown_once = false;
  base::WeakPtr<WebContents> GetWeakPtr() { return weak_.GetWeakPtr(); }
  NavigationController controller;
  bool discarded = false;
  bool before_unload = false;
  bool web_rtc = false;
  std::vector<int> host_keeps;
  bool can_keep_history = true;
  bool history_saved = false;
  bool keep_when_closed = false;
  std::vector<int> kept_by = {22};

 private:
  Profile* profile_;
  base::WeakPtrFactory<WebContents> weak_{this};
};
}

namespace performance_manager {
struct Graph {};
struct PageNode {
  Graph* GetGraph() const { return nullptr; }
  bool UsesWebRTC() const { return contents->web_rtc; }
  content::WebContents* contents = nullptr;
};
struct PerformanceManager {
  static bool IsAvailable() { return true; }
  static base::WeakPtr<PageNode> GetPrimaryPageNodeForWebContents(content::WebContents* contents) {
    static PageNode node;
    static base::WeakPtrFactory<PageNode> weak{&node};
    node.contents = contents;
    return weak.GetWeakPtr();
  }
};
namespace policies {
enum class CannotDiscardReason { kVisible = 4, kAudible = 5, kNotWebOrInternal = 10, kCapturingAudio = 16, kActiveTab = 22, kFormInteractions = 26 };
enum class CanDiscardResult { kEligible, kProtected };
struct DiscardEligibilityPolicy {
  enum class DiscardReason { PROACTIVE };
  static DiscardEligibilityPolicy* GetFromGraph(Graph*) {
    static DiscardEligibilityPolicy policy;
    return &policy;
  }
  CanDiscardResult CanDiscardWithCustomRecentVisibilityWindow(const PageNode* page, DiscardReason, base::TimeDelta,
                                                              std::vector<CannotDiscardReason>* reasons) {
    for (int kept : page->contents->kept_by) reasons->push_back(static_cast<CannotDiscardReason>(kept));
    return reasons->empty() ? CanDiscardResult::kEligible : CanDiscardResult::kProtected;
  }
};
}
}

namespace mojom {
enum class LifecycleUnitDiscardReason { EXTERNAL };
}
namespace resource_coordinator {
struct TabLifecycleUnitExternal {
  static TabLifecycleUnitExternal* FromWebContents(content::WebContents* contents) {
    static TabLifecycleUnitExternal unit;
    unit.contents = contents;
    return &unit;
  }
  bool DiscardTab(::mojom::LifecycleUnitDiscardReason) { return contents->discarded = true; }
  content::WebContents* contents = nullptr;
};
}

namespace ardia {
inline std::set<base::FilePath> g_deleting;
inline bool IsProfileDeletionPending(const base::FilePath& path) { return g_deleting.contains(path); }
inline void LoadProfileUnlessDeleted(const base::FilePath& path, base::OnceCallback<void(Profile*)> done) {
  g_browser_process->profile_manager()->WhenDestroyed(
      path, base::BindOnce(
                [](base::FilePath folder, base::OnceCallback<void(Profile*)> loaded) {
                  ProfileManager* manager = g_browser_process->profile_manager();
                  Profile* profile = manager->GetProfileByPath(folder);
                  std::move(loaded).Run(profile ? profile : manager->Load(folder.BaseName().value()));
                },
                path, std::move(done)));
}
inline bool CanKeepTabHistory(content::WebContents* contents) { return contents->can_keep_history; }
inline bool KeepTabHistory(content::WebContents* contents) { return contents->history_saved; }
inline bool KeepTabHistoryWhenClosed(content::WebContents* contents) {
  return contents->keep_when_closed = contents->history_saved;
}
}

namespace extensions {
struct Activity {
  enum Type { MESSAGE, MESSAGE_PORT };
};
namespace mojom {
enum class APIPermissionID { kNativeMessaging };
}
struct PermissionsData {
  bool HasAPIPermission(mojom::APIPermissionID) const { return native; }
  bool native = false;
};
struct Extension {
  const std::string& id() const { return id_; }
  const PermissionsData* permissions_data() const { return &permissions; }
  std::string id_ = "extension";
  PermissionsData permissions;
};
struct ExtensionRegistry {
  static ExtensionRegistry* Get(Profile*) {
    static ExtensionRegistry registry;
    return &registry;
  }
  const std::vector<std::shared_ptr<Extension>>& enabled_extensions() const { return enabled; }
  std::vector<std::shared_ptr<Extension>> enabled;
};
struct ProcessManager {
  struct ServiceWorkerKeepaliveData {
    Activity::Type activity_type;
    content::ServiceWorkerExternalRequestTimeoutType timeout_type;
  };
  static ProcessManager* Get(Profile*) {
    static ProcessManager manager;
    return &manager;
  }
  std::vector<ServiceWorkerKeepaliveData> GetServiceWorkerKeepaliveDataForRecords(const std::string&) { return held; }
  bool GetBackgroundHostForExtension(const std::string&) { return background_page; }
  std::vector<ServiceWorkerKeepaliveData> held;
  bool background_page = false;
};
}

enum class TabRemovedReason { kDeleted, kInsertedIntoOtherTabStrip };
struct RemovedTab {
  content::WebContents* contents;
  TabRemovedReason remove_reason;
};
struct TabStripModelChange {
  struct Remove {
    std::vector<RemovedTab> contents;
  };
};

class TabStripModel {
 public:
  static constexpr int kNoTab = -1;
  bool empty() const { return tabs.empty(); }
  int count() const { return static_cast<int>(tabs.size()); }
  content::WebContents* GetWebContentsAt(int index) const { return tabs[index].get(); }
  int GetIndexOfWebContents(content::WebContents* contents) const {
    for (int i = 0; i < count(); ++i) {
      if (tabs[i].get() == contents) return i;
    }
    return kNoTab;
  }
  void DetachAndDeleteWebContentsAt(int index) {
    std::unique_ptr<content::WebContents> gone = std::move(tabs[index]);
    tabs.erase(tabs.begin() + index);
    removed({{{gone.get(), TabRemovedReason::kDeleted}}});
  }
  std::vector<std::unique_ptr<content::WebContents>> tabs;
  std::function<void(const TabStripModelChange::Remove&)> removed;
};

class BrowserWindowInterface {
 public:
  explicit BrowserWindowInterface(Profile* profile) : profile_(profile) {}
  Profile* GetProfile() const { return profile_; }
  TabStripModel* GetTabStripModel() { return &model; }
  bool IsDeleteScheduled() const { return delete_scheduled; }
  base::WeakPtr<BrowserWindowInterface> GetWeakPtr() { return weak_.GetWeakPtr(); }
  TabStripModel model;
  bool delete_scheduled = false;
  bool attempting_to_close = false;

 private:
  Profile* profile_;
  base::WeakPtrFactory<BrowserWindowInterface> weak_{this};
};
class Browser : public BrowserWindowInterface {
 public:
  using BrowserWindowInterface::BrowserWindowInterface;
};

struct UnloadController {
  static UnloadController* From(BrowserWindowInterface* browser) {
    static UnloadController controller;
    controller.closing = browser->attempting_to_close;
    return &controller;
  }
  bool is_attempting_to_close_browser() const { return closing; }
  bool closing = false;
};

struct GlobalBrowserCollection {
  static GlobalBrowserCollection* GetInstance() {
    static GlobalBrowserCollection collection;
    return &collection;
  }
  template <typename F>
  void ForEach(F visit) {
    for (Browser* browser : std::vector(browsers)) {
      if (!visit(browser)) return;
    }
  }
  std::vector<Browser*> browsers;
};

namespace ardia::desktop {
inline bool PageAnswersForm(content::WebContents* contents) {
  return contents->GetController().GetLastCommittedEntry()->GetHasPostData();
}

class DesktopTabObserver {
 public:
  static DesktopTabObserver* FromWebContents(content::WebContents* contents) {
    auto found = All().find(contents);
    return found == All().end() ? nullptr : found->second.get();
  }
  static std::map<content::WebContents*, std::unique_ptr<DesktopTabObserver>>& All() {
    static std::map<content::WebContents*, std::unique_ptr<DesktopTabObserver>> all;
    return all;
  }
  static int TabIdOf(content::WebContents*) { return 1; }
  const std::string& key() const { return key_; }
  bool closing_after_unload() const { return closing; }
  bool OnlyShowedOpeningBlank() const { return only_blank; }
  bool closed_by_host() const { return closed_by_host_; }
  void set_closed_by_host() { closed_by_host_ = true; }
  void ReleaseKey(bool notify_close = false) {
    if (notify_close) closes.push_back(key_);
    key_.clear();
  }
  static inline std::vector<std::string> closes;
  std::string key_;
  bool closing = false;
  bool only_blank = false;
  bool closed_by_host_ = false;
};

class DesktopHostCore {
 public:
  static Browser* BrowserOf(content::WebContents* contents) {
    for (Browser* browser : GlobalBrowserCollection::GetInstance()->browsers) {
      if (browser->model.GetIndexOfWebContents(contents) != TabStripModel::kNoTab) return browser;
    }
    return nullptr;
  }
  content::WebContents* FindTab(const std::string& key) const {
    auto found = tabs_.find(key);
    return found == tabs_.end() ? nullptr : found->second.get();
  }
  bool UnloadTabKeepingHistory(content::WebContents* contents);
  void HandleTabRemoved(Browser* browser, const TabStripModelChange::Remove& remove,
                        base::RepeatingCallback<void(Browser*, const std::string&)> hide_if_shown);
  std::map<std::string, raw_ptr<content::WebContents>> tabs_;
  std::map<int, int> offers_;
  bool creating_tab_ = false;
  bool moving_tab_ = false;
  raw_ptr<content::WebContents> closing_tab_by_host_ = nullptr;
};

inline std::string StringArg(const base::DictValue& args, std::string_view key) {
  const std::string* found = args.FindString(key);
  return found ? *found : std::string();
}

using ProfileDirectoryFn = base::RepeatingCallback<std::optional<std::string>(std::string_view)>;
using DesktopProfileCallback = base::OnceCallback<void(Profile*)>;
struct ParsedDesktopProfile {
  std::string directory;
  bool off_the_record = false;
};
inline std::optional<ParsedDesktopProfile> ParseDesktopProfile(std::string_view name,
                                                               ProfileDirectoryFn directory = {}) {
  if (name == "bad/name") return std::nullopt;
  const bool off_the_record = name.starts_with('@');
  const std::string_view original = off_the_record ? name.substr(1) : name;
  const std::optional<std::string> stored = directory ? directory.Run(original) : std::string(original);
  if (!stored) return std::nullopt;
  return ParsedDesktopProfile{*stored, off_the_record};
}
inline base::FilePath DesktopProfilePath(ProfileManager* manager, const ParsedDesktopProfile& parsed) {
  return manager->user_data_dir().Append(base::FilePath(parsed.directory));
}
struct DesktopPrivateSessions {
  static DesktopPrivateSessions* Get() {
    static DesktopPrivateSessions sessions;
    return &sessions;
  }
  bool IsReleased(std::string_view) const { return false; }
  bool IsEnding(Profile*) const { return false; }
  void Open(const std::string&, Profile* original, DesktopProfileCallback opened) { std::move(opened).Run(original); }
};
using DesktopProfileOpReply = base::OnceCallback<void(base::DictValue)>;
inline base::DictValue OkDict() {
  base::DictValue ok;
  ok.Set("ok", true);
  return ok;
}
inline base::DictValue ErrorDict(std::string error) {
  base::DictValue failed;
  failed.Set("error", std::move(error));
  return failed;
}
void FinishDesktopProfileLoad(DesktopProfileOpReply done, base::RepeatingCallback<bool()> is_shutting_down,
                              Profile* profile);
void ResolveDesktopProfile(std::string_view name, bool create_otr_if_needed, DesktopProfileCallback done,
                           ProfileDirectoryFn directory = {}, std::string session_name = {});
}

#endif
