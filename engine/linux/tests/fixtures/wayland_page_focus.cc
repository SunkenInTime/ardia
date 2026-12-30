#include <cassert>
#include <cstdint>
#include <functional>
#include <iostream>
#include <map>
#include <string>
#include <string_view>
#include <utility>

struct Browser {};
namespace content {
struct WebContents {
  Browser* browser;
  int focuses = 0;
  void Focus() { ++focuses; }
};
}

namespace base {
template <class... Args>
auto BindOnce(Args&&... args) {
  return std::bind_front(std::forward<Args>(args)...);
}
}

struct LinuxAppHost {
  struct HostedBrowser {
    std::string shown;
    uint64_t focus_generation = 0;
  };
  std::map<Browser*, HostedBrowser> hosted_;
  std::map<std::string, content::WebContents*> tabs;
  Browser* keyboard = nullptr;
  bool wayland = true;
  bool background = false;
  int x11_focuses = 0;
  int notices = 0;
  std::function<void()> pending;

  LinuxAppHost* ui_task_runner_ = this;
  LinuxAppHost& weak_factory_ = *this;
  static constexpr int FROM_HERE = 0;
  LinuxAppHost* GetWeakPtr() { return this; }
  void PostTask(int, std::function<void()> task) { pending = std::move(task); }
  bool IsRunningOnWayland() { return wayland; }
  bool BackgroundInstance() { return background; }
  uint32_t X11WindowOf(Browser*) { return wayland ? 0 : 1; }
  void FocusX11PageWindow(uint32_t) { ++x11_focuses; }
  Browser* BrowserOf(content::WebContents* tab) { return tab->browser; }
  content::WebContents* FindTab(const std::string& key) { return tabs[key]; }
  bool WaylandPageHasKeyboardFocus(Browser* browser) { return keyboard == browser; }
  Browser* WaylandPageSurfaceOf(Browser* browser) { return browser; }
  void NotePage(Browser*, bool) { ++notices; }

  FOCUS_TAB
  NOTE_FOCUS

  struct FocusHook {
    LinuxAppHost* host;
    explicit operator bool() const { return host != nullptr; }
    void Run(content::WebContents* tab) { host->FocusTab(tab); }
  };
  void ReplyOk(bool& reply) { reply = true; }
  bool Dispatch(content::WebContents* contents, std::string_view method, bool& reply) {
    struct { FocusHook focus; } hooks{{this}};
    DISPATCH_FOCUS
    return false;
  }
};

int main() {
  Browser schedule, library;
  Browser* owners[] = {&library, &schedule, nullptr};
  for (Browser* at_request : owners) {
    for (Browser* at_notice : owners) {
      for (bool shown : {true, false}) {
        for (bool released : {false, true}) {
          LinuxAppHost host;
          content::WebContents page{&schedule}, sibling{&schedule}, other{&library};
          host.hosted_[&schedule].shown = shown ? "schedule" : "sibling";
          host.hosted_[&library].shown = "library";
          host.tabs = {{"schedule", &page}, {"sibling", &sibling}, {"library", &other}};
          host.keyboard = at_request;
          bool reply = false;
          assert(host.Dispatch(&page, "focus", reply) && reply);
          const bool granted = shown && at_request == &schedule;
          assert(page.focuses == granted);
          assert(static_cast<bool>(host.pending) == granted);
          host.keyboard = at_notice;
          if (released) ++host.hosted_[&schedule].focus_generation;
          if (host.pending) std::exchange(host.pending, {})();
          assert(host.notices == (granted && !released && at_notice == &schedule));
          host.keyboard = &library;
          assert(host.Dispatch(&other, "focus", reply) && other.focuses == 1);
        }
      }
    }
  }
  for (bool background : {false, true}) {
    LinuxAppHost host;
    host.wayland = false;
    host.background = background;
    content::WebContents page{&schedule};
    bool reply = false;
    assert(host.Dispatch(&page, "focus", reply) && reply);
    assert(page.focuses == 1 && host.x11_focuses == !background);
    assert(!host.pending);
  }
  std::cout << "ok\n";
}
