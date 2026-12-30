#include <cassert>
#include <cstdint>
#include <functional>
#include <map>
#include <set>
#include <vector>

#include "ardia/desktop/ac_desktop_extension_windows_policy.h"

using HWND = int*;
constexpr int FROM_HERE = 0;
constexpr int GA_ROOTOWNER = 3;
HWND foreground = nullptr;
HWND GetForegroundWindow() {
  return foreground;
}
int page, second;
HWND GetAncestor(HWND window, int) {
  return window == &page ? &second : window;
}
uint64_t ParentId(HWND window) {
  return reinterpret_cast<uintptr_t>(window);
}
bool IsWindow(HWND window) {
  return window != nullptr;
}

namespace base {
struct SingleThreadTaskRunner {
  static SingleThreadTaskRunner* GetCurrentDefault() {
    static SingleThreadTaskRunner runner;
    return &runner;
  }
  std::vector<std::function<void()>> tasks;
  void PostTask(int, std::function<void()> task) { tasks.push_back(task); }
  void Drain() {
    for (auto& task : tasks) {
      task();
    }
    tasks.clear();
  }
};

template <typename T>
T* Unretained(T* host) {
  return host;
}
template <typename F, typename T, typename... Args>
auto BindOnce(F method, T* host, Args... args) {
  return [=] { std::invoke(method, host, args...); };
}
}

namespace app_windows {
std::vector<uint64_t> focus_order_;
@@RECORD@@
}

struct ExtensionWindows {
  struct Report {
    bool focused = false;
  };
  std::map<uint64_t, Report> reports_;
  void FocusMoved() {}
  @@DESKTOP@@
};

struct BrowserWindowInterface {};
struct Browser : BrowserWindowInterface {};

struct Host {
  struct Hosted {
    HWND parent;
  };
  std::map<Browser*, Hosted> hosted_;
  ExtensionWindows extension_windows_;
  std::set<HWND> attached_windows_;
  bool IsOwnPageParent(HWND) { return false; }
  struct Weak {
    Host* host;
    Host* GetWeakPtr() { return host; }
  } weak_factory_{this};
  std::set<HWND> front_pages_, keyboard_wanted_, automation_parents_;
  HWND users_parent_ = nullptr;
  HWND last_browser = nullptr;

  void ApplyWantedKeyboard(HWND) { assert(false); }
  void ActivateFrontPage(HWND parent) {
    if (front_pages_.contains(parent) && IsUsersParent(parent)) {
      last_browser = parent;
    }
  }

  @@HOST@@
};

int main() {
  namespace policy = ardia::desktop_extension_windows;
  int first, automation;
  Host owner;
  Browser main_page, peek;
  owner.hosted_[&main_page] = {&second};
  owner.hosted_[&peek] = {&second};
  policy::Membership membership;
  membership.SetList(ParentId(&second), {10});
  const auto placed =
      membership.Place({{10, owner.ParentOfBrowser(&main_page), 1},
                        {11, owner.ParentOfBrowser(&peek), 1}});
  assert(placed.size() == 1);
  const auto& tabs = placed.at({ParentId(&second), 1});
  assert((tabs == std::vector<int>{10, 11}));
  assert(policy::ChooseActive(tabs, {10, 11}, 11) == 11);
  assert(policy::ChooseActive(tabs, {11, 10}, 11) == 11);

  for (int order = 0; order < 216; ++order) {
    Host host;
    host.front_pages_ = host.attached_windows_ = {&first, &second, &automation};
    host.automation_parents_.insert(&automation);
    auto* tasks = base::SingleThreadTaskRunner::GetCurrentDefault();
    foreground = &first;
    host.ActivateFrontPage(&first);
    host.extension_windows_.reports_[ParentId(&first)].focused = true;
    app_windows::focus_order_ = {ParentId(&first)};
    HWND expected = &first;
    int remaining = order;
    for (int step = 0; step < 3; ++step) {
      const int event = remaining % 6;
      remaining /= 6;
      if (event == 5) {
        tasks->Drain();
      } else if (event == 4) {
        foreground = nullptr;
        host.PageActivationChanged(nullptr);
      } else if (event == 3) {
        foreground = &page;
        expected = &second;
        host.last_browser = &second;
        host.PageActivationChanged(&page);
      } else {
        foreground = event == 0 ? &first : event == 1 ? &second : &automation;
        if (foreground != &automation) {
          expected = foreground;
        }
        host.ParentActivated(foreground);
      }
    }
    foreground = nullptr;
    tasks->Drain();
    assert(host.users_parent_ == expected);
    assert(host.last_browser == expected);
    assert(app_windows::focus_order_.front() == ParentId(expected));
    assert(app_windows::focus_order_.size() <= 2);
    if (expected == &second) {
      assert(!host.extension_windows_.reports_[ParentId(&first)].focused);
    }
  }
}
