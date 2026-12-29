#include "fake_chromium.h"

namespace {

using sessions::SerializedNavigationEntry;
using sessions::TabRestoreService;
using sessions::tab_restore::Tab;

std::vector<std::string> g_histories;
std::vector<base::OnceCallback<void(bool)>> g_deleting;

using Page = std::pair<std::string, std::string>;

std::unique_ptr<Tab> MakeTab(std::vector<Page> pages, int current = 0) {
  auto tab = std::make_unique<Tab>();
  for (auto& [url, key] : pages) {
    tab->navigations.emplace_back(url, key);
  }
  tab->current_navigation_index = current;
  return tab;
}

template <typename Holder>
std::unique_ptr<Holder> Hold(std::unique_ptr<Tab> first, std::unique_ptr<Tab> second) {
  auto holder = std::make_unique<Holder>();
  holder->tabs.push_back(std::move(first));
  holder->tabs.push_back(std::move(second));
  return holder;
}

struct World {
  World() : profile(std::make_shared<Profile>()) {
    g_histories.clear();
    g_deleting.clear();
    profile->self = profile;
    profile->service = &service;
  }
  ~World() { profile->self.reset(); }

  void Forget(std::vector<base::Value> keys) {
    base::DictValue args;
    args.lists["keys"] = std::move(keys);
    ardia::Call call(profile.get(), std::move(args), &outcome);
    ac_tab_restore_forget_keys(call);
  }
  void FilesDone(bool deleted) {
    assert(outcome.replies == 0 && g_deleting.size() == 1);
    std::move(g_deleting[0]).Run(deleted);
    g_deleting.clear();
  }
  std::string Pages() const {
    std::string said;
    for (const auto& entry : service.entries()) {
      said += said.empty() ? "" : " | ";
      if (entry->type == sessions::tab_restore::Type::TAB) {
        Add(static_cast<const Tab&>(*entry), said);
        continue;
      }
      said += "[";
      for (const auto& tab : TabRestoreService::TabsOf(entry.get())) {
        Add(*tab, said);
      }
      said += "]";
    }
    return said;
  }
  static void Add(const Tab& tab, std::string& said) {
    for (size_t i = 0; i < tab.navigations.size(); ++i) {
      said += tab.navigations[i].url() + (static_cast<int>(i) == tab.current_navigation_index ? "* " : " ");
    }
  }
  void Answered(int tabs) {
    if (!g_deleting.empty()) {
      FilesDone(true);
    }
    assert(outcome.replies == 1 && outcome.error.empty());
    assert(outcome.result.FindInt("tabs") == tabs);
  }

  TabRestoreService service;
  std::shared_ptr<Profile> profile;
  ardia::Outcome outcome;
};

const std::vector<std::string> kCleaned = {"rewrite", "delete last session"};

void AWholeTabGoesEvenIfOnlyOnePageHasTheKey() {
  for (int current = 0; current < 3; ++current) {
    for (int stamped = 0; stamped < 3; ++stamped) {
      World world;
      std::vector<Page> pages = {{"a", ""}, {"b", ""}, {"c", ""}};
      pages[stamped].second = "gone";
      world.service.entries_.push_back(MakeTab(pages, current));
      world.service.entries_.push_back(MakeTab({{"d", "kept"}, {"e", "kept"}}, 1));
      world.Forget({"gone"});
      world.Answered(1);
      assert(world.Pages() == "d e* ");
      assert(world.service.steps == kCleaned);
    }
  }
}

void OtherTabsKeepEveryPageAndTheirPlace() {
  World world;
  world.service.entries_.push_back(MakeTab({{"same", "one"}, {"a", "one"}}, 1));
  world.service.entries_.push_back(MakeTab({{"same", "two"}, {"b", "two"}, {"c", "two"}}, 1));
  world.service.entries_.push_back(MakeTab({{"same", ""}, {"d", ""}}, 0));
  world.Forget({"one", "never seen"});
  world.Answered(1);
  assert(world.Pages() == "same b* c  | same* d ");
}

void ATabThatAlsoHasAKeptKeyStays() {
  World world;
  world.service.entries_.push_back(MakeTab({{"a", "gone"}, {"b", "kept"}}, 1));
  world.Forget({"gone"});
  world.Answered(0);
  assert(world.Pages() == "a b* ");
}

void TabsInsideWindowsGroupsAndSplitsGoToo() {
  World world;
  world.service.entries_.push_back(Hold<sessions::tab_restore::Window>(MakeTab({{"a", "one"}, {"b", ""}}, 1), MakeTab({{"c", "two"}})));
  world.service.entries_.push_back(Hold<sessions::tab_restore::Group>(MakeTab({{"d", "one"}}), MakeTab({{"e", "one"}})));
  world.service.entries_.push_back(Hold<sessions::tab_restore::Split>(MakeTab({{"f", "one"}}), MakeTab({{"g", "two"}})));
  world.Forget({"one"});
  world.Answered(4);
  assert(world.Pages() == "[c* ] | [g* ]");
}

void NoKeysTouchNothing() {
  for (const std::vector<base::Value>& keys : {std::vector<base::Value>{}, {base::Value("")}, {base::Value(7)}}) {
    World world;
    world.service.loaded = false;
    world.service.entries_.push_back(MakeTab({{"a", "one"}, {"b", ""}}));
    world.Forget(keys);
    world.Answered(0);
    assert(world.Pages() == "a* b " && world.service.steps.empty() && g_histories.empty());
  }
  World world;
  ardia::Call call(world.profile.get(), base::DictValue(), &world.outcome);
  ac_tab_restore_forget_keys(call);
  assert(world.outcome.replies == 1 && world.outcome.error == "no keys" && world.service.steps.empty());
}

void AKeyWithoutAnEntryStillCleansTheFiles() {
  World world;
  world.service.entries_.push_back(MakeTab({{"a", "kept"}}));
  world.Forget({"pushed out"});
  world.Answered(0);
  assert(world.Pages() == "a* " && world.service.steps == kCleaned);
  assert(g_histories == std::vector<std::string>{"pushed out"});
}

void AFileThatStaysIsAnErrorAndTheNextTryCanWork() {
  World world;
  world.service.entries_.push_back(MakeTab({{"a", "gone"}}));
  world.service.entries_.push_back(MakeTab({{"b", "kept"}}));
  world.Forget({"gone"});
  assert(world.Pages() == "b* " && world.service.steps == kCleaned);
  world.FilesDone(false);
  assert(world.outcome.replies == 1 && world.outcome.error == "a tab's history file couldn't be deleted");
  world.outcome = {};
  world.Forget({"gone"});
  assert(g_histories == (std::vector<std::string>{"gone", "gone"}));
  world.Answered(0);
  assert(world.Pages() == "b* ");
}

void ItWaitsForTheLastSessionsTabs() {
  World world;
  world.service.loaded = false;
  world.service.entries_.push_back(MakeTab({{"new", "one"}}));
  world.service.last_session.push_back(MakeTab({{"old", "two"}, {"older", ""}}));
  world.service.last_session.push_back(MakeTab({{"kept", "three"}}));
  world.Forget({"one", "two"});
  assert(world.outcome.replies == 0 && world.service.steps == std::vector<std::string>{"load"});
  world.service.FinishLoading();
  world.Answered(2);
  assert(world.Pages() == "kept* " && world.service.observers() == 0);
  assert(world.service.steps == (std::vector<std::string>{"load", "rewrite", "delete last session"}));
}

void AProfileThatGoesAwayIsAnswered() {
  World world;
  world.service.loaded = false;
  world.Forget({"one"});
  world.profile->self.reset();
  auto profile = std::exchange(world.profile, std::make_shared<Profile>());
  profile.reset();
  world.service.FinishLoading();
  assert(world.outcome.replies == 1 && world.outcome.error == "profile went away");
  assert(world.service.steps == std::vector<std::string>{"load"} && g_histories.empty());
}

void APrivateProfileIsRefused() {
  World world;
  world.profile->off_the_record = true;
  world.Forget({"one"});
  assert(world.outcome.replies == 1 && world.outcome.error == "no tab restore service");
  assert(world.service.steps.empty() && g_histories.empty());
}

}

namespace ardia::tab_restore_internal {
std::string PackNavigations(int, base::span<const sessions::SerializedNavigationEntry>) {
  return "state";
}
void ForgetTabHistories(Profile*, const base::flat_set<std::string>& keys, base::OnceCallback<void(bool)> then) {
  g_histories.insert(g_histories.end(), keys.begin(), keys.end());
  g_deleting.push_back(std::move(then));
}
}

int main() {
  AWholeTabGoesEvenIfOnlyOnePageHasTheKey();
  OtherTabsKeepEveryPageAndTheirPlace();
  ATabThatAlsoHasAKeptKeyStays();
  TabsInsideWindowsGroupsAndSplitsGoToo();
  NoKeysTouchNothing();
  AKeyWithoutAnEntryStillCleansTheFiles();
  AFileThatStaysIsAnErrorAndTheNextTryCanWork();
  ItWaitsForTheLastSessionsTabs();
  AProfileThatGoesAwayIsAnswered();
  APrivateProfileIsRefused();
  std::puts("closed tab keys scenarios passed");
}
