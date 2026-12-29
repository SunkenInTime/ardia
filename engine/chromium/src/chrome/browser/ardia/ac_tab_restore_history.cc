// Copyright 2026 Ardia. Apache-2.0.

#include <algorithm>
#include <map>
#include <memory>
#include <optional>
#include <set>
#include <string>
#include <utility>
#include <vector>

#include "base/base64.h"
#include "base/containers/span.h"
#include "base/files/file_enumerator.h"
#include "base/files/file_path.h"
#include "base/files/file_util.h"
#include "base/functional/callback_helpers.h"
#include "base/json/json_writer.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/pickle.h"
#include "base/scoped_multi_source_observation.h"
#include "base/scoped_observation.h"
#include "base/strings/string_number_conversions.h"
#include "base/strings/string_util.h"
#include "base/task/sequenced_task_runner.h"
#include "base/time/time.h"
#include "base/timer/timer.h"
#include "chrome/browser/ardia/ac_engine.h"
#include "chrome/browser/ardia/ac_tab_history_files.h"
#include "chrome/browser/ardia/ac_tab_restore.h"
#include "chrome/browser/ardia/ac_tab_restore_internal.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/extensions/extension_tab_util.h"
#include "chrome/browser/history/history_service_factory.h"
#include "chrome/browser/lifetime/browser_shutdown.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/profiles/profile_manager.h"
#include "chrome/browser/profiles/profile_manager_observer.h"
#include "chrome/browser/sessions/session_common_utils.h"
#include "components/history/core/browser/history_service.h"
#include "components/history/core/browser/history_service_observer.h"
#include "components/history/core/browser/history_types.h"
#include "components/keyed_service/core/service_access_type.h"
#include "components/sessions/content/content_serialized_navigation_builder.h"
#include "components/sessions/content/content_serialized_navigation_driver.h"
#include "components/sessions/content/extended_info_handler.h"
#include "components/sessions/core/serialized_navigation_entry.h"
#include "components/sessions/core/session_constants.h"
#include "content/public/browser/navigation_controller.h"
#include "content/public/browser/navigation_entry.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/web_contents_observer.h"
#include "content/public/browser/web_contents_user_data.h"
#include "url/gurl.h"

namespace ardia {

namespace {

constexpr int kNavigationStateVersion = 1;
constexpr int kMaxNavigationEntryBytes = 256 * 1024;
constexpr int kTabHistoryVersion = 1;
constexpr base::TimeDelta kTabHistorySaveDelay = base::Milliseconds(2500);
constexpr base::TimeDelta kTabHistoryKeep = base::Days(90);

}

namespace tab_restore_internal {

std::string PackNavigations(
    int selected,
    base::span<const sessions::SerializedNavigationEntry> navigations) {
  base::Pickle pickle;
  pickle.WriteInt(kNavigationStateVersion);
  pickle.WriteInt(selected);
  pickle.WriteInt(static_cast<int>(navigations.size()));
  for (const auto& navigation : navigations) {
    navigation.WriteToPickle(kMaxNavigationEntryBytes, &pickle);
  }
  return base::Base64Encode(pickle.AsBytes());
}

}

namespace {

using tab_restore_internal::kTabKey;
using tab_restore_internal::PackNavigations;

struct TabKeyData : public base::SupportsUserData::Data {
  explicit TabKeyData(std::string key) : key(std::move(key)) {}
  std::string key;
};
const char kTabKeyData[] = "ac_tab";

class TabKeyHandler : public sessions::ExtendedInfoHandler {
 public:
  std::string GetExtendedInfo(content::NavigationEntry* entry) const override {
    auto* data = static_cast<TabKeyData*>(entry->GetUserData(kTabKeyData));
    return data ? data->key : std::string();
  }
  void RestoreExtendedInfo(const std::string& info,
                           content::NavigationEntry* entry) override {
    entry->SetUserData(kTabKeyData, std::make_unique<TabKeyData>(info));
  }
};

void RegisterTabKey() {
  static bool registered = false;
  if (registered) {
    return;
  }
  registered = true;
  sessions::ContentSerializedNavigationDriver::GetInstance()
      ->RegisterExtendedInfoHandler(kTabKey, std::make_unique<TabKeyHandler>());
}

base::FilePath TabHistoryDir(Profile* profile) {
  return TabHistoryPaths(profile->GetPath()).files;
}

std::optional<std::string> TabHistoryOf(content::WebContents* contents,
                                        const std::string& generation) {
  content::NavigationController& controller = contents->GetController();
  const int current = controller.GetLastCommittedEntryIndex();
  content::NavigationEntry* shown = controller.GetLastCommittedEntry();
  if (current < 0 || !shown || shown->IsInitialEntry()) {
    return std::nullopt;
  }
  const int first = std::max(0, current - sessions::gMaxPersistNavigationCount);
  const int end = std::min(controller.GetEntryCount(),
                           current + sessions::gMaxPersistNavigationCount + 1);
  std::vector<sessions::SerializedNavigationEntry> navigations;
  int selected = -1;
  for (int i = first; i < end; ++i) {
    content::NavigationEntry* entry = controller.GetEntryAtIndex(i);
    if (!entry || entry->IsInitialEntry() ||
        !ShouldTrackURLForRestore(entry->GetVirtualURL())) {
      continue;
    }
    if (i == current) {
      selected = static_cast<int>(navigations.size());
    }
    navigations.push_back(
        sessions::ContentSerializedNavigationBuilder::FromNavigationEntry(
            i, entry));
  }
  if (selected < 0) {
    return std::nullopt;
  }
  return base::WriteJson(
      base::DictValue()
          .Set("version", kTabHistoryVersion)
          .Set("url", shown->GetURL().spec())
          .Set("virtualUrl", shown->GetVirtualURL().spec())
          .Set("generation", generation)
          .Set("state", PackNavigations(selected, navigations)));
}

void DeleteTabHistory(base::FilePath path) {
  DeleteTabHistoryFile(path);
}

bool DeleteTabHistories(std::vector<base::FilePath> paths) {
  bool deleted = true;
  for (const base::FilePath& path : paths) {
    deleted = DeleteTabHistoryFile(path) && deleted;
  }
  return deleted;
}

class TabKeyBinding;

std::set<TabKeyBinding*>& LiveBindings() {
  static base::NoDestructor<std::set<TabKeyBinding*>> bindings;
  return *bindings;
}

void PruneTabHistory(base::FilePath dir) {
  const base::Time cutoff = base::Time::Now() - kTabHistoryKeep;
  base::FileEnumerator files(dir, false, base::FileEnumerator::FILES);
  for (base::FilePath path = files.Next(); !path.empty(); path = files.Next()) {
    if (files.GetInfo().GetLastModifiedTime() < cutoff) {
      base::DeleteFile(path);
    }
  }
}

void PruneTabHistoryOnce(Profile* profile) {
  static base::NoDestructor<std::set<base::FilePath>> pruned;
  base::FilePath dir = TabHistoryDir(profile);
  if (pruned->insert(dir).second) {
    TabHistoryFiles()->PostTask(FROM_HERE,
                                base::BindOnce(&PruneTabHistory, dir));
  }
}

class TabKeyBinding : public content::WebContentsObserver,
                      public content::WebContentsUserData<TabKeyBinding> {
 public:
  ~TabKeyBinding() override { LiveBindings().erase(this); }

  Profile* profile() const {
    return Profile::FromBrowserContext(web_contents()->GetBrowserContext());
  }
  const std::string& key() const { return key_; }

  void Resave() { SaveSoon(); }

  std::optional<std::string> HistoryToKeep() const {
    Profile* profile = SavingProfile();
    std::optional<std::string> generation =
        profile ? TabHistoryGeneration(profile->GetPath()) : std::nullopt;
    return generation ? TabHistoryOf(web_contents(), *generation) : std::nullopt;
  }

  bool kept() const { return kept_; }

  void Keep() {
    if (kept_ || keeping_) {
      return;
    }
    std::optional<std::string> history = HistoryToKeep();
    if (!history) {
      return;
    }
    save_timer_.Stop();
    unsaved_ = false;
    keeping_ = true;
    const int revision = ++keep_revision_;
    TabHistoryFiles()->PostTaskAndReplyWithResult(
        FROM_HERE,
        base::BindOnce(
            [](base::FilePath path, std::string data) {
              WriteTabHistory(path, data);
              std::string saved;
              return base::ReadFileToStringWithMaxSize(path, &saved, data.size()) &&
                     saved == data;
            },
            HistoryFile(SavingProfile()), std::move(*history)),
        base::BindOnce(
            [](base::WeakPtr<TabKeyBinding> binding, int revision, bool saved) {
              if (binding && binding->keep_revision_ == revision) {
                binding->keeping_ = false;
                binding->kept_ = saved;
              }
            },
            weak_factory_.GetWeakPtr(), revision));
  }

  bool KeepWhenClosed() {
    keep_when_closed_ = kept_;
    return kept_;
  }

  void Bind(std::string key) {
    key_ = std::move(key);
    Stamp();
    SaveSoon();
  }

  void DidStartNavigation(content::NavigationHandle*) override {
    ForgetKept();
    Stamp();
  }
  void NavigationEntryCommitted(const content::LoadCommittedDetails&) override {
    Stamp();
    SaveSoon();
  }
  void NavigationListPruned(const content::PrunedDetails&) override {
    SaveSoon();
  }
  void NavigationEntriesDeleted() override { SaveSoon(); }
  void NavigationEntryChanged(const content::EntryChangedDetails&) override {
    SaveSoon();
  }
  void WebContentsDestroyed() override {
    save_timer_.Stop();
    Profile* profile = SavingProfile();
    if (!profile) {
      return;
    }
    if (keep_when_closed_ || browser_shutdown::IsTryingToQuit() ||
        browser_shutdown::HasShutdownStarted() || profile->ShutdownStarted()) {
      if (unsaved_) {
        Save();
      }
      return;
    }
    TabHistoryFiles()->PostTask(
        FROM_HERE, base::BindOnce(&DeleteTabHistory, HistoryFile(profile)));
  }

 private:
  friend class content::WebContentsUserData<TabKeyBinding>;
  explicit TabKeyBinding(content::WebContents* contents)
      : content::WebContentsObserver(contents),
        content::WebContentsUserData<TabKeyBinding>(*contents) {
    LiveBindings().insert(this);
  }

  void StampEntry(content::NavigationEntry* entry) {
    auto* data = static_cast<TabKeyData*>(entry->GetUserData(kTabKeyData));
    if (!data || data->key != key_) {
      entry->SetUserData(kTabKeyData, std::make_unique<TabKeyData>(key_));
    }
  }

  void Stamp() {
    content::NavigationController& controller = web_contents()->GetController();
    for (int i = 0; i < controller.GetEntryCount(); ++i) {
      StampEntry(controller.GetEntryAtIndex(i));
    }
    if (content::NavigationEntry* pending = controller.GetPendingEntry()) {
      StampEntry(pending);
    }
  }

  Profile* SavingProfile() const {
    Profile* profile =
        Profile::FromBrowserContext(web_contents()->GetBrowserContext());
    return profile && !profile->IsOffTheRecord() && !key_.empty() ? profile
                                                                  : nullptr;
  }

  base::FilePath HistoryFile(Profile* profile) const {
    return TabHistoryDir(profile).AppendASCII(base::HexEncode(key_));
  }

  void ForgetKept() {
    kept_ = false;
    keeping_ = false;
    keep_when_closed_ = false;
    ++keep_revision_;
  }

  void SaveSoon() {
    ForgetKept();
    unsaved_ = true;
    if (!save_timer_.IsRunning() && SavingProfile()) {
      save_timer_.Start(
          FROM_HERE, kTabHistorySaveDelay,
          base::BindOnce(&TabKeyBinding::Save, base::Unretained(this)));
    }
  }

  void Save() {
    unsaved_ = false;
    Profile* profile = SavingProfile();
    if (!profile) {
      return;
    }
    std::optional<std::string> generation =
        TabHistoryGeneration(profile->GetPath());
    if (!generation) {
      SaveSoon();
      return;
    }
    base::FilePath path = HistoryFile(profile);
    std::optional<std::string> history =
        TabHistoryOf(web_contents(), *generation);
    TabHistoryFiles()->PostTask(
        FROM_HERE, history
                       ? base::BindOnce(base::IgnoreResult(&WriteTabHistory),
                                        std::move(path), std::move(*history))
                       : base::BindOnce(&DeleteTabHistory, std::move(path)));
  }

  std::string key_;
  bool unsaved_ = false;
  bool keep_when_closed_ = false;
  bool kept_ = false;
  bool keeping_ = false;
  int keep_revision_ = 0;
  base::OneShotTimer save_timer_;
  base::WeakPtrFactory<TabKeyBinding> weak_factory_{this};

  WEB_CONTENTS_USER_DATA_KEY_DECL();
};

WEB_CONTENTS_USER_DATA_KEY_IMPL(TabKeyBinding);

class TabHistoryCleaner : public history::HistoryServiceObserver,
                          public ProfileManagerObserver {
 public:
  static void Start() { static base::NoDestructor<TabHistoryCleaner> cleaner; }

  TabHistoryCleaner() {
    ProfileManager* manager =
        g_browser_process ? g_browser_process->profile_manager() : nullptr;
    if (!manager) {
      return;
    }
    profiles_.Observe(manager);
    for (Profile* profile : manager->GetLoadedProfiles()) {
      Watch(profile);
    }
  }

  void OnProfileAdded(Profile* profile) override { Watch(profile); }

  void OnProfileManagerDestroying() override {
    history_.RemoveAllObservations();
    watched_.clear();
    profiles_.Reset();
  }

  void OnHistoryDeletions(history::HistoryService* service,
                          const history::DeletionInfo& info) override {
    auto it = watched_.find(service);
    if (it == watched_.end() || info.is_from_expiration()) {
      return;
    }
    Profile* profile = it->second;
    ClearTabHistory(profile->GetPath());
    for (TabKeyBinding* binding : LiveBindings()) {
      if (binding->profile() == profile) {
        binding->Resave();
      }
    }
  }

  void HistoryServiceBeingDeleted(history::HistoryService* service) override {
    if (history_.IsObservingSource(service)) {
      history_.RemoveObservation(service);
    }
    watched_.erase(service);
  }

 private:
  void Watch(Profile* profile) {
    if (!profile || profile->IsOffTheRecord()) {
      return;
    }
    history::HistoryService* service = HistoryServiceFactory::GetForProfile(
        profile, ServiceAccessType::EXPLICIT_ACCESS);
    if (!service || history_.IsObservingSource(service)) {
      return;
    }
    watched_[service] = profile;
    history_.AddObservation(service);
    LoadTabHistoryGeneration(profile->GetPath(), base::TimeDelta());
  }

  std::map<history::HistoryService*, Profile*> watched_;
  base::ScopedMultiSourceObservation<history::HistoryService,
                                     history::HistoryServiceObserver>
      history_{this};
  base::ScopedObservation<ProfileManager, ProfileManagerObserver> profiles_{
      this};
};

}

namespace tab_restore_internal {

void ForgetTabHistories(Profile* profile,
                        const base::flat_set<std::string>& keys,
                        base::OnceCallback<void(bool deleted)> then) {
  std::vector<base::FilePath> paths;
  for (const std::string& key : keys) {
    const bool open = std::ranges::any_of(
        LiveBindings(), [&](const TabKeyBinding* binding) {
          return binding->key() == key && binding->profile() == profile;
        });
    if (!open) {
      paths.push_back(
          TabHistoryDir(profile).AppendASCII(base::HexEncode(key)));
    }
  }
  TabHistoryFiles()->PostTaskAndReplyWithResult(
      FROM_HERE, base::BindOnce(&DeleteTabHistories, std::move(paths)),
      std::move(then));
}

}

void StartTabHistoryCleaner() {
  TabHistoryCleaner::Start();
}

bool CanKeepTabHistory(content::WebContents* contents) {
  TabKeyBinding* binding = TabKeyBinding::FromWebContents(contents);
  return binding && binding->HistoryToKeep().has_value();
}

bool KeepTabHistory(content::WebContents* contents) {
  TabKeyBinding* binding = TabKeyBinding::FromWebContents(contents);
  if (!binding) {
    return false;
  }
  binding->Keep();
  return binding->kept();
}

bool KeepTabHistoryWhenClosed(content::WebContents* contents) {
  TabKeyBinding* binding = TabKeyBinding::FromWebContents(contents);
  return binding && binding->KeepWhenClosed();
}

}

using ardia::Call;

AC_PROFILE_CALL(ac_tab_history_generation) {
  ardia::AskTabHistoryGeneration(
      call.profile()->GetPath(),
      base::BindOnce(
          [](ardia::Reply reply, std::optional<std::string> generation) {
            if (!generation) {
              return reply.Error("the last clear isn't finished");
            }
            reply.Send(
                base::DictValue().Set("generation", std::move(*generation)));
          },
          call.TakeReply()));
}

AC_PROFILE_CALL(ac_tab_restore_tag) {
  const std::string key = call.String("key");
  content::WebContents* contents = nullptr;
  if (key.empty() ||
      !extensions::ExtensionTabUtil::GetTabById(
          static_cast<int>(call.Double("tab", -1)), call.profile(), false,
          &contents) ||
      !contents) {
    return call.TakeReply().Error("no such tab");
  }
  ardia::RegisterTabKey();
  if (!call.profile()->IsOffTheRecord()) {
    ardia::StartTabHistoryCleaner();
    ardia::PruneTabHistoryOnce(call.profile());
  }
  ardia::TabKeyBinding::CreateForWebContents(contents);
  ardia::TabKeyBinding::FromWebContents(contents)->Bind(key);
  call.TakeReply().Ok();
}
