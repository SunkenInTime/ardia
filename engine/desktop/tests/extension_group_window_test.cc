#include <cassert>
#include <map>
#include <optional>
#include <vector>

#define BUILDFLAG(flag) 1

namespace tab_groups { using TabGroupId = int; }
namespace tabs {
struct TabInterface {
  int group;
  std::optional<int> window;
  int GetGroup() const { return group; }
  TabInterface* GetContents() { return this; }
};
}

struct BrowserWindowInterface {
  static auto* From(BrowserWindowInterface* browser) {
    return browser->has_tab_list ? browser : nullptr;
  }
  int session;
  std::optional<int> parent;
  std::vector<tabs::TabInterface*> tabs;
  bool has_tab_list = true;
  struct Session {
    int value;
    int id() const { return value; }
  };
  Session GetSessionID() const { return {session}; }
  const auto& GetAllTabs() const { return tabs; }
};

using TabListInterface = BrowserWindowInterface;

BrowserWindowInterface* owner;
BrowserWindowInterface* FindBrowserWithGroup(int) { return owner; }

namespace ardia_app_windows {
bool Hides(BrowserWindowInterface* browser) { return browser->parent.has_value(); }
std::optional<int> WindowIdOfTab(tabs::TabInterface* tab) { return tab->window; }
int WindowIdOfHost(BrowserWindowInterface* browser) { return *browser->parent; }
}

@@RESOLVE@@

struct TabStripModel {
  bool empty;
  bool present = true;
  bool null_lookup = false;
  TabStripModel* group_model() { return this; }
  bool ContainsTabGroup(int) const { return present; }
  const TabStripModel* GetTabGroup(int id) const {
    assert(ContainsTabGroup(id));
    return null_lookup ? nullptr : this;
  }
  bool IsEmpty() const { return empty; }
};

struct TabGroupChange {
  enum Type { kClosed };
  enum class TabGroupClosureReason { kGroupClosed, kDetachedToAnotherTabstrip };
  struct CloseChange {
    TabGroupClosureReason cause;
    std::vector<tabs::TabInterface*> detached;
    auto reason() const { return cause; }
    auto GetDetachedTabs() const {
      assert(cause == TabGroupClosureReason::kDetachedToAnotherTabstrip);
      return detached;
    }
  };
  Type type;
  int group;
  CloseChange close;
  const CloseChange* GetCloseChange() const { return &close; }
};

struct Observer {
  virtual void TabGroupedStateChanged(TabStripModel*, std::optional<int>,
                                      std::optional<int>, tabs::TabInterface*, int) = 0;
};

struct Router : Observer {
@@REMOVAL@@
  Router* owner_ = this;
  std::optional<int> removed_window;

  void DispatchGroupRemoved(int group) {
    removed_window = TakeClosingWindow(group);
  }

  void OnTabGroupChanged(const TabGroupChange& change) {
    switch (change.type) {
@@CLOSED@@
    }
  }
};

void CheckRemoval() {
  for (int mask = 0; mask < 256; ++mask) {
    Router router;
    std::map<int, int> expected;
    for (int step = 0; step < 4; ++step) {
      const int action = (mask >> (step * 2)) & 3;
      const int group = (action & 1) + 1;
      if (action < 2) {
        TabStripModel model{true};
        tabs::TabInterface member{group, step + 10};
        router.TabGroupedStateChanged(&model, group, std::nullopt, &member, 0);
        expected[group] = *member.window;
      } else {
        auto id = router.TakeClosingWindow(group);
        assert(id.has_value() == expected.contains(group));
        if (id) assert(*id == expected.at(group));
        expected.erase(group);
      }
    }
    for (int group : {1, 2}) {
      auto id = router.TakeClosingWindow(group);
      assert(id.has_value() == expected.contains(group));
      if (id) assert(*id == expected.at(group));
      assert(!router.TakeClosingWindow(group));
    }
  }
  Router router;
  TabStripModel model{false};
  tabs::TabInterface member{2, 10};
  router.TabGroupedStateChanged(&model, 2, std::nullopt, &member, 0);
  assert(!router.TakeClosingWindow(2));
  using Reason = TabGroupChange::TabGroupClosureReason;
  tabs::TabInterface second{2, 20};
  router.OnTabGroupChanged({TabGroupChange::kClosed, 2,
                            {Reason::kDetachedToAnotherTabstrip, {&member, &second}}});
  assert(router.removed_window == 10);
  assert(!router.TakeClosingWindow(2));
  router.OnTabGroupChanged({TabGroupChange::kClosed, 2,
                            {Reason::kDetachedToAnotherTabstrip, {}}});
  assert(!router.removed_window);
  model.empty = true;
  router.TabGroupedStateChanged(&model, 2, std::nullopt, &second, 0);
  router.OnTabGroupChanged({TabGroupChange::kClosed, 2, {Reason::kGroupClosed, {}}});
  assert(router.removed_window == 20);
  model.null_lookup = true;
  router.TabGroupedStateChanged(&model, 2, std::nullopt, &member, 0);
  assert(!router.TakeClosingWindow(2));
  model.present = false;
  router.TabGroupedStateChanged(&model, 2, std::nullopt, &member, 0);
  assert(!router.TakeClosingWindow(2));
}

namespace extension_misc {
constexpr int kUnknownWindowId = -1;
constexpr int kCurrentWindowId = -2;
}

struct Group {
  int window_id;
  int ToValue() const { return window_id; }
};

struct ExtensionTabUtil {
  static int GetWindowId(int browser) { return browser; }
  static Group CreateTabGroupObject(int id, int) { return {GetWindowIdOfGroup(id)}; }
};

struct Results : std::vector<int> {
  void Append(int id) { push_back(id); }
};

struct Query;
namespace ardia_app_windows { std::optional<int> CurrentWindowId(Query*); }

struct Query {
  std::optional<int> current;
  std::vector<int> Run(std::optional<int> filter, int current_browser) {
    struct Params {
      struct Info { std::optional<int> window_id; } query_info;
    } data{{filter}};
    auto* params = &data;
    Results result_list;
    std::optional<int> visual_data = 0;
@@FILTER@@
    for (int id : {1, 2}) {
@@APPEND@@
    }
    return result_list;
  }
};

std::optional<int> ardia_app_windows::CurrentWindowId(Query* query) { return query->current; }

int main() {
  CheckRemoval();
  tabs::TabInterface other{1, 30}, member{2, 10}, pending{2, std::nullopt};
  BrowserWindowInterface hosted{99, 30, {&other, &pending, &member}};
  owner = &hosted;
  hosted.has_tab_list = false;
  assert(GetWindowIdOfGroup(2) == 30);
  hosted.has_tab_list = true;
  assert(GetWindowIdOfGroup(2) == 10);
  assert(GetWindowIdOfGroup(1) == 30);
  Query query{10};
  assert(query.Run(std::nullopt, 98) == std::vector<int>({30, 10}));
  assert(query.Run(30, 98) == std::vector<int>({30}));
  assert(query.Run(99, 98).empty());
  assert(query.Run(-2, 98) == std::vector<int>({10}));
  query.current = 30;
  assert(query.Run(-2, 98) == std::vector<int>({30}));
  assert(query.Run(10, 98) == std::vector<int>({10}));
  member.window = 20;
  assert(GetWindowIdOfGroup(2) == 20);
  hosted.tabs = {&other};
  assert(GetWindowIdOfGroup(2) == 30);
  hosted.tabs.clear();
  assert(GetWindowIdOfGroup(2) == 30);
  hosted.parent = -1;
  assert(GetWindowIdOfGroup(2) == -1);
  hosted.parent.reset();
  assert(GetWindowIdOfGroup(2) == 99);
  query.current.reset();
  assert(query.Run(-2, 99) == std::vector<int>({99, 99}));
  owner = nullptr;
  assert(GetWindowIdOfGroup(2) == -1);
}
