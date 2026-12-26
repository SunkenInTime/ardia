#include <cassert>
#include <cstdio>

#include "ardia/desktop/ac_desktop_profile_unloading.h"
#include "profile_unloading_world.h"

using namespace ardia::desktop;
using Observer = DesktopTabObserver;

namespace {

struct World {
  World() {
    g_browser_process = &process;
    ardia::g_deleting.clear();
    browser_shutdown::g_quitting = false;
    Observer::closes.clear();
    extensions::ExtensionRegistry::Get(nullptr)->enabled = {std::make_shared<extensions::Extension>()};
    *extensions::ProcessManager::Get(nullptr) = {};
    work = process.manager->Load("Work");
    hooks.find_tab = base::BindRepeating([](World* w, const std::string& key) { return w->core.FindTab(key); }, this);
    hooks.hosts_without_showing =
        base::BindRepeating([](World* w, Browser* b) { return !w->shown.contains(b) && !w->foreign.contains(b); }, this);
    hooks.shows_extension_view = base::BindRepeating([](World* w, Profile*) { return w->extension_view; }, this);
    hooks.kept_awake = base::BindRepeating([](content::WebContents* page) { return page->host_keeps; });
    hooks.close_browser = base::BindRepeating([](World* w, Browser* b) {
      w->closing.push_back(b);
      ++w->asked_to_close;
    }, this);
    hooks.forget_profile = base::BindRepeating([](World* w, Profile*) { ++w->forgotten; }, this);
  }
  ~World() {
    base::SingleThreadTaskRunner::GetCurrentDefault()->Clear();
    Observer::All().clear();
    GlobalBrowserCollection::GetInstance()->browsers.clear();
  }
  content::WebContents* Tab(const std::string& key, Profile* profile = nullptr) {
    profile = profile ? profile : work;
    auto browser = std::make_unique<Browser>(profile);
    process.manager->AddKeepAlive(profile, ProfileKeepAliveOrigin::kBrowserWindow);
    Browser* raw = browser.get();
    raw->model.tabs.push_back(std::make_unique<content::WebContents>(profile));
    raw->model.removed = [this, raw](const TabStripModelChange::Remove& remove) {
      core.HandleTabRemoved(raw, remove, {});
      Observer::All().erase(remove.contents[0].contents);
      if (raw->model.empty() && !stays_open_without_tabs) {
        raw->attempting_to_close = true;
        closing.push_back(raw);
      }
    };
    content::WebContents* page = raw->model.tabs[0].get();
    core.tabs_[key] = page;
    Observer::All()[page] = std::make_unique<Observer>();
    Observer::All()[page]->key_ = key;
    GlobalBrowserCollection::GetInstance()->browsers.push_back(raw);
    browsers.push_back(std::move(browser));
    keys.push_back(key);
    return page;
  }
  Browser* BrowserOf(content::WebContents* page) { return DesktopHostCore::BrowserOf(page); }
  std::string Ask(const std::string& op, const std::string& profile = "Work") {
    base::ListValue tabs;
    for (const std::string& key : keys) tabs.Append(base::Value(key));
    base::DictValue args;
    args.Set("op", op);
    args.Set("profile", profile);
    args.Set("tabs", base::Value(std::move(tabs)));
    std::optional<base::Value> answer = DispatchDesktopIdleProfileOp(args, hooks);
    assert(answer);
    return answer->is_none() ? "ready" : answer->GetString();
  }
  std::string Sleep() { return Ask("sleepIdleProfile"); }
  std::string Unload() { return Ask("unloadIdleProfile"); }
  void CloseWindows() {
    auto& open = GlobalBrowserCollection::GetInstance()->browsers;
    for (Browser* browser : closing) {
      Profile* profile = browser->GetProfile();
      std::erase(open, browser);
      std::erase_if(browsers, [browser](const auto& owned) { return owned.get() == browser; });
      process.manager->RemoveKeepAlive(profile, ProfileKeepAliveOrigin::kBrowserWindow);
    }
    closing.clear();
  }
  void RunTasks() { base::SingleThreadTaskRunner::GetCurrentDefault()->RunImmediate(); }
  Profile* Loaded() { return process.manager->GetProfileByPath(base::FilePath("/profiles/Work")); }
  void Request(Profile** found, int* answers, const char* name = "Work") {
    ResolveDesktopProfile(name, name[0] == '@', base::BindOnce([](Profile** out, int* count, Profile* profile) {
                            *out = profile;
                            ++*count;
                          }, found, answers));
  }
  void Wake(Profile** woken, int* answers) {
    ResolveDesktopProfile("Work", false, base::BindOnce([](Profile** out, int* count, Profile* profile) {
                            *out = profile;
                            FinishDesktopProfileLoad(base::BindOnce([](int* loaded, base::DictValue answer) {
                                                       *loaded += !answer.FindString("error");
                                                     }, count), {}, profile);
                          }, woken, answers));
  }

  BrowserProcess process;
  Profile* work = nullptr;
  DesktopHostCore core;
  DesktopIdleProfileHooks hooks;
  std::vector<std::unique_ptr<Browser>> browsers;
  std::vector<std::string> keys;
  std::vector<Browser*> closing;
  std::set<Browser*> shown;
  std::set<Browser*> foreign;
  bool extension_view = false;
  bool stays_open_without_tabs = false;
  int forgotten = 0;
  int asked_to_close = 0;
};

void AnIdleProfileSleepsThenUnloadsWithItsHistory() {
  World w;
  content::WebContents* one = w.Tab("one");
  content::WebContents* two = w.Tab("two");
  assert(w.Sleep() == "sleeping" && one->discarded && two->discarded);
  assert(w.Sleep() == "sleeping");
  one->history_saved = true;
  assert(w.Sleep() == "sleeping");
  two->history_saved = true;
  assert(w.Sleep() == "ready");
  assert(w.Unload() == "busy" && w.forgotten == 0 && w.closing.empty());
  assert(w.core.UnloadTabKeepingHistory(one));
  assert(Observer::closes == std::vector<std::string>{"one"} && !w.core.FindTab("one"));
  assert(w.Unload() == "busy");
  assert(w.core.UnloadTabKeepingHistory(two));
  assert((Observer::closes == std::vector<std::string>{"one", "two"}));
  assert(w.Unload() == "pending" && w.forgotten == 1 && w.closing.size() == 2 && w.asked_to_close == 0);
  w.CloseWindows();
  assert(!w.Loaded() && w.process.manager->ending.size() == 1);
  assert(w.Unload() == "released");
}

void AWindowLeftWithoutTabsIsClosed() {
  World w;
  w.stays_open_without_tabs = true;
  content::WebContents* page = w.Tab("page");
  page->discarded = page->history_saved = true;
  assert(w.core.UnloadTabKeepingHistory(page) && w.closing.empty());
  assert(w.Unload() == "pending" && w.asked_to_close == 1);
  w.CloseWindows();
  assert(!w.Loaded());
  World leaving;
  Browser* browser = leaving.BrowserOf(leaving.Tab("page"));
  leaving.shown.insert(browser);
  browser->delete_scheduled = true;
  assert(leaving.Unload() == "pending" && leaving.asked_to_close == 0);
}

void AnotherProfilesWindowsChangeNothing() {
  World w;
  Profile* other = w.process.manager->Load("Other");
  w.shown.insert(w.BrowserOf(w.Tab("other", other)));
  content::WebContents* page = w.Tab("page");
  page->discarded = page->history_saved = true;
  assert(w.Sleep() == "ready" && w.core.UnloadTabKeepingHistory(page) && w.Unload() == "pending");
  Profile* woken = nullptr;
  int answers = 0;
  w.Wake(&woken, &answers);
  w.CloseWindows();
  w.Tab("another", other);
  w.process.manager->MarkForDeletion(other);
  w.RunTasks();
  assert(w.Loaded() && woken == w.work);
  w.process.manager->AddKeepAlive(w.work, ProfileKeepAliveOrigin::kBackgroundMode);
  w.process.manager->RemoveKeepAlive(w.work, ProfileKeepAliveOrigin::kBackgroundMode);
  w.RunTasks();
  assert(w.Loaded());
}

void AHeldProfileLetsGoWhenItIsDestroyedOrTheAppQuits() {
  for (const bool quits : {true, false}) {
    World w;
    w.process.manager->AddKeepAlive(w.work, ProfileKeepAliveOrigin::kBackgroundMode);
    assert(w.Unload() == "pending");
    Profile* woken = nullptr;
    int answers = 0;
    w.Wake(&woken, &answers);
    if (!quits) w.process.manager->DestroyWhileHeld(w.work);
    w.RunTasks();
    assert((w.Loaded() != nullptr) == quits);
  }
  World w;
  w.work->WillBeDestroyed();
  assert(ReleaseDesktopIdleProfile(w.work) == "released" && w.Loaded());
}

void ATabThatOnlyJustFellAsleepSettlesFirst() {
  World w;
  content::WebContents* page = w.Tab("page");
  page->history_saved = true;
  assert(w.Sleep() == "sleeping" && page->discarded);
  assert(w.Sleep() == "ready");
}

void ANewTabNobodyUsedDoesNotKeepItsProfile() {
  World w;
  content::WebContents* page = w.Tab("new tab");
  page->history_saved = true;
  page->kept_by = {4, 10, 22};
  assert(w.Sleep() == "page" && !page->discarded);
  Observer::FromWebContents(page)->only_blank = true;
  assert(w.Sleep() == "sleeping" && page->discarded);
  assert(w.Sleep() == "ready" && w.core.UnloadTabKeepingHistory(page) && w.Unload() == "pending");
  const std::function<void(content::WebContents*)> uses[] = {
      [](auto* blank) { blank->web_rtc = true; },
      [](auto* blank) { blank->before_unload = true; },
      [](auto* blank) { blank->kept_by = {10, 16, 22}; },
  };
  for (const auto& use : uses) {
    World used;
    page = used.Tab("new tab");
    page->kept_by = {4, 10, 22};
    Observer::FromWebContents(page)->only_blank = true;
    use(page);
    assert(used.Sleep() == "page" && !page->discarded);
  }
  World closing;
  page = closing.Tab("new tab");
  Observer::FromWebContents(page)->only_blank = Observer::FromWebContents(page)->closing = true;
  assert(closing.Sleep() == "page" && !page->discarded);
}

void APageOpenedInTheBackgroundAndNeverShownSleeps() {
  for (const std::vector<int>& kept_by : {std::vector<int>{4, 22}, {4}, {22}, {}}) {
    World w;
    content::WebContents* page = w.Tab("page");
    page->kept_by = kept_by;
    assert(w.Sleep() == "sleeping" && page->discarded);
  }
  World shown;
  content::WebContents* page = shown.Tab("page");
  page->kept_by = {4, 22};
  shown.shown.insert(shown.BrowserOf(page));
  assert(shown.Sleep() == "window" && page->kept_by.size() == 2);
}

void AProfileWithNoTabsIsReleasedAtOnce() {
  World w;
  assert(w.Sleep() == "ready" && w.Unload() == "released" && !w.Loaded());
}

void WhatKeepsAProfile() {
  struct Keep {
    const char* reason;
    std::function<void(World&, content::WebContents*)> set;
  };
  static download::DownloadItem running, dropped{download::DownloadItem::INTERRUPTED};
  using Timeout = content::ServiceWorkerExternalRequestTimeoutType;
  using extensions::Activity;
  const auto held = [](Activity::Type activity, Timeout timeout) {
    extensions::ProcessManager::Get(nullptr)->held = {{activity, timeout}};
  };
  const Keep keeps[] = {
      {"profile", [](World&, auto*) { browser_shutdown::g_quitting = true; }},
      {"profile", [](World& w, auto*) { w.work->regular = false; }},
      {"profile", [](World& w, auto*) { ardia::g_deleting.insert(w.work->GetPath()); }},
      {"private", [](World& w, auto*) { w.work->private_open = true; }},
      {"download", [](World& w, auto*) { w.work->downloads.items = {&dropped, &running}; }},
      {"nativeMessaging", [&](World&, auto*) { held(Activity::MESSAGE_PORT, Timeout::kDoesNotTimeout); }},
      {"nativeMessaging",
       [](World&, auto*) {
         extensions::ProcessManager::Get(nullptr)->background_page = true;
         extensions::ExtensionRegistry::Get(nullptr)->enabled[0]->permissions.native = true;
       }},
      {"window", [](World& w, auto*) { w.extension_view = true; }},
      {"window", [](World& w, auto* page) { w.shown.insert(w.BrowserOf(page)); }},
      {"window", [](World& w, auto* page) { w.BrowserOf(page)->attempting_to_close = true; }},
      {"tab", [](World& w, auto*) { w.keys.clear(); }},
      {"history", [](World&, auto* page) { page->can_keep_history = false; }},
      {"page", [](World&, auto* page) { page->before_unload = true; }},
      {"page", [](World&, auto* page) { page->controller.entry.posted = true; }},
      {"page", [](World&, auto* page) { page->web_rtc = true; }},
      {"page", [](World&, auto* page) { page->host_keeps = {106}; }},
      {"page", [](World&, auto* page) { page->kept_by = {22, 5}; }},
      {"page", [](World&, auto* page) { page->kept_by = {26}; }},
      {"page", [](World&, auto* page) { Observer::FromWebContents(page)->closing = true; }},
  };
  for (const Keep& keep : keeps) {
    World w;
    content::WebContents* other = w.Tab("other");
    content::WebContents* page = w.Tab("page");
    keep.set(w, page);
    assert(w.Sleep() == keep.reason);
    assert(!other->discarded && !page->discarded && w.Loaded());
  }
  const std::function<void()> leaves[] = {
      [&] { held(Activity::MESSAGE_PORT, Timeout::kDefault); },
      [&] { held(Activity::MESSAGE, Timeout::kDoesNotTimeout); },
      [] { extensions::ProcessManager::Get(nullptr)->background_page = true; },
      [] { extensions::ExtensionRegistry::Get(nullptr)->enabled[0]->permissions.native = true; },
  };
  for (const auto& leave : leaves) {
    World w;
    w.Tab("page");
    w.work->downloads.items = {&dropped};
    leave();
    assert(w.Sleep() == "sleeping");
  }
}

void AKeepThatStartsAfterTheTabsUnloadedKeepsTheProfile() {
  World w;
  w.work->private_open = true;
  assert(w.Unload() == "busy" && w.Loaded() && w.forgotten == 0);
}

void OnlyARegularLoadedProfileUnloads() {
  World w;
  w.process.manager->Load("Default");
  assert(w.Ask("sleepIdleProfile", "Default") == "profile" && w.Ask("unloadIdleProfile", "Default") == "busy");
  assert(w.Ask("sleepIdleProfile", "@Work") == "profile" && w.Ask("unloadIdleProfile", "@Work") == "busy");
  assert(w.Ask("sleepIdleProfile", "bad/name") == "profile" && w.Ask("unloadIdleProfile", "bad/name") == "busy");
  assert(w.Ask("sleepIdleProfile", "Gone") == "profile" && w.Ask("unloadIdleProfile", "Gone") == "released");
  base::DictValue other;
  other.Set("op", "info");
  assert(!DispatchDesktopIdleProfileOp(other, w.hooks));
}

void OnlyASleepingBoundTabWithSavedHistoryUnloads() {
  const std::function<void(World&, content::WebContents*)> refusals[] = {
      [](World&, auto* page) { page->discarded = false; },
      [](World&, auto* page) { page->history_saved = false; },
      [](World&, auto*) { browser_shutdown::g_quitting = true; },
      [](World& w, auto* page) { w.BrowserOf(page)->attempting_to_close = true; },
      [](World& w, auto*) { w.core.moving_tab_ = true; },
      [](World& w, auto*) { w.core.creating_tab_ = true; },
      [](World& w, auto*) { w.core.tabs_.clear(); },
      [](World&, auto* page) { Observer::FromWebContents(page)->closing = true; },
      [](World&, auto* page) { Observer::FromWebContents(page)->closed_by_host_ = true; },
      [](World&, auto* page) { Observer::All().erase(page); },
  };
  for (const auto& refuse : refusals) {
    World w;
    content::WebContents* page = w.Tab("page");
    page->discarded = page->history_saved = true;
    refuse(w, page);
    assert(!w.core.UnloadTabKeepingHistory(page));
    assert(w.BrowserOf(page) && Observer::closes.empty() && !page->keep_when_closed);
  }
  World w;
  assert(!w.core.UnloadTabKeepingHistory(nullptr));
}

void AWakeBeforeTheProfileIsGoneKeepsIt() {
  World w;
  content::WebContents* page = w.Tab("page");
  page->discarded = page->history_saved = true;
  assert(w.Sleep() == "ready" && w.core.UnloadTabKeepingHistory(page) && w.Unload() == "pending");
  Profile* woken = nullptr;
  int answers = 0;
  w.Wake(&woken, &answers);
  assert(answers == 1 && woken == w.work);
  w.CloseWindows();
  w.RunTasks();
  assert(w.Loaded() == w.work && w.process.manager->loads == 1);
  w.keys.clear();
  w.Tab("again");
  w.RunTasks();
  w.Wake(&woken, &answers);
  w.RunTasks();
  assert(answers == 2 && w.Loaded() == w.work);
  w.process.manager->RemoveKeepAlive(w.work, ProfileKeepAliveOrigin::kBrowserWindow);
  assert(!w.Loaded());
}

void ARequestThatOpensNothingLetsTheProfileGo() {
  World w;
  content::WebContents* page = w.Tab("page");
  page->discarded = page->history_saved = true;
  assert(w.core.UnloadTabKeepingHistory(page) && w.Unload() == "pending");
  Profile* found = nullptr;
  int answers = 0;
  w.Request(&found, &answers);
  assert(answers == 1 && found == w.work);
  w.CloseWindows();
  w.RunTasks();
  assert(!w.Loaded());
}

void AWokenProfileUnloadsAgain() {
  World w;
  content::WebContents* page = w.Tab("page");
  page->discarded = page->history_saved = true;
  assert(w.core.UnloadTabKeepingHistory(page) && w.Unload() == "pending");
  Profile* woken = nullptr;
  int answers = 0;
  w.Wake(&woken, &answers);
  w.CloseWindows();
  w.RunTasks();
  assert(w.Loaded() && w.Unload() == "pending");
  w.RunTasks();
  assert(!w.Loaded());
}

void DeletingAWokenProfileLetsItGo() {
  World w;
  w.process.manager->AddKeepAlive(w.work, ProfileKeepAliveOrigin::kBackgroundMode);
  assert(w.Unload() == "pending");
  Profile* woken = nullptr;
  int answers = 0;
  w.Wake(&woken, &answers);
  w.process.manager->RemoveKeepAlive(w.work, ProfileKeepAliveOrigin::kBackgroundMode);
  w.RunTasks();
  assert(w.Loaded());
  w.process.manager->MarkForDeletion(w.work);
  w.RunTasks();
  assert(!w.Loaded());
}

void AWakeWhileTheProfileIsBeingDestroyedWaitsForIt() {
  World w;
  assert(w.Unload() == "released" && !w.Loaded());
  Profile* woken = nullptr;
  Profile* also = nullptr;
  int answers = 0;
  w.Wake(&woken, &answers);
  w.Request(&also, &answers, "@Work");
  w.RunTasks();
  assert(answers == 0 && w.process.manager->loads == 1);
  w.process.manager->FinishDestroying();
  w.RunTasks();
  assert(answers == 2 && woken && woken == w.Loaded() && also == woken && w.process.manager->loads == 2);
}

void AProfileWhoseLastTabClosesDuringTheUnloadIsWaitedFor() {
  World w;
  content::WebContents* page = w.Tab("page");
  page->discarded = page->history_saved = true;
  assert(w.Sleep() == "ready");
  w.closing = {w.BrowserOf(page)};
  w.CloseWindows();
  assert(!w.Loaded());
  Profile* woken = nullptr;
  int answers = 0;
  w.Wake(&woken, &answers);
  assert(answers == 0);
  w.process.manager->FinishDestroying();
  w.RunTasks();
  assert(answers == 1 && woken == w.Loaded() && w.process.manager->loads == 2);
}

void AProfileKeptUnderAnotherFolderNameUnloads() {
  World w;
  Profile* stored = w.process.manager->Load("Ardia _57ork");
  w.work = stored;
  w.hooks.profile_directory = base::BindRepeating([](std::string_view name) {
    return name == "Work" ? std::optional<std::string>("Ardia _57ork") : std::nullopt;
  });
  content::WebContents* page = w.Tab("page");
  page->history_saved = true;
  assert(w.Sleep() == "sleeping" && page->discarded);
  assert(w.Sleep() == "ready");
  assert(w.core.UnloadTabKeepingHistory(page));
  assert(w.Unload() == "pending");
  w.CloseWindows();
  assert(!w.process.manager->GetProfileByPath(base::FilePath("/profiles/Ardia _57ork")) && w.Loaded());
  assert(w.Unload() == "released");
  assert(w.Ask("sleepIdleProfile", "unknown") == "profile" && w.Ask("unloadIdleProfile", "unknown") == "busy");
}

void AProfileThatNeverLeftIsNotHeld() {
  World w;
  Profile* woken = nullptr;
  int answers = 0;
  w.Wake(&woken, &answers);
  assert(answers == 1 && woken == w.work);
  w.process.manager->ClearFirstBrowserWindowKeepAlive(w.work);
  assert(!w.Loaded());
}

}

int main() {
  AnIdleProfileSleepsThenUnloadsWithItsHistory();
  AWindowLeftWithoutTabsIsClosed();
  AnotherProfilesWindowsChangeNothing();
  AHeldProfileLetsGoWhenItIsDestroyedOrTheAppQuits();
  ATabThatOnlyJustFellAsleepSettlesFirst();
  ANewTabNobodyUsedDoesNotKeepItsProfile();
  APageOpenedInTheBackgroundAndNeverShownSleeps();
  AProfileWithNoTabsIsReleasedAtOnce();
  WhatKeepsAProfile();
  AKeepThatStartsAfterTheTabsUnloadedKeepsTheProfile();
  OnlyARegularLoadedProfileUnloads();
  OnlyASleepingBoundTabWithSavedHistoryUnloads();
  AWakeBeforeTheProfileIsGoneKeepsIt();
  ARequestThatOpensNothingLetsTheProfileGo();
  AWokenProfileUnloadsAgain();
  DeletingAWokenProfileLetsItGo();
  AWakeWhileTheProfileIsBeingDestroyedWaitsForIt();
  AProfileWhoseLastTabClosesDuringTheUnloadIsWaitedFor();
  AProfileKeptUnderAnotherFolderNameUnloads();
  AProfileThatNeverLeftIsNotHeld();
  std::puts("profile unloading scenarios passed");
}
