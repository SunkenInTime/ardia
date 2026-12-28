#include <iostream>
#include <optional>

#include "../../ardiacore-desktop/tests/extension_view_stand_ins.h"

#define FROM_HERE 0
#define LOG(level) std::ostream(nullptr)

std::vector<std::function<void()>> posted;
std::function<void()> time_out;

struct BrowserCollectionObserver {
  virtual ~BrowserCollectionObserver() = default;
  virtual void OnBrowserClosed(BrowserWindowInterface* browser) = 0;
};
struct GlobalBrowserCollection {
  static GlobalBrowserCollection* GetInstance() { return nullptr; }
};

namespace base {
template <class T>
struct NoDestructor {
  T& operator*() { return value; }
  T value;
};
template <class T>
struct WeakPtr {
  explicit operator bool() const { return owner; }
  T* get() const { return owner; }
  T* owner;
};
template <class T>
struct WeakPtrFactory {
  explicit WeakPtrFactory(T* owner) : owner(owner) {}
  WeakPtr<T> GetWeakPtr() { return {owner}; }
  T* owner;
};
template <class, class Observer>
struct ScopedObservation {
  explicit ScopedObservation(Observer*) {}
  void Observe(GlobalBrowserCollection*) {}
};
int Seconds(int seconds) { return seconds; }
struct OneShotTimer {
  ~OneShotTimer() { time_out = nullptr; }
  void Start(int, int seconds, std::function<void()> run) {
    assert(seconds == 10);
    time_out = std::move(run);
  }
};
struct SingleThreadTaskRunner {
  static SingleThreadTaskRunner* GetCurrentDefault() { static SingleThreadTaskRunner all; return &all; }
  void PostTask(int, std::function<void()> run) { posted.push_back(std::move(run)); }
};
}

namespace ardiacore {
enum class ExtensionViewKind { kPopup, kSidePanel };
struct WindowHost {
  static WindowHost* ForBrowser(Browser*) { static WindowHost host; return &host; }
  bool internal() const { return false; }
};
struct TabBridge { static void GetOrCreate(content::WebContents*) {} };
int asked = 0;
bool HostExtensionActionPopup(content::WebContents*, const std::string&, int request) {
  asked = request;
  return true;
}

namespace {
struct HostedView {
  HostedView(std::unique_ptr<extensions::ExtensionViewHost> host, Browser*, ExtensionViewKind)
      : host(std::move(host)) {}
  content::WebContents* contents() { return &page; }
  void set_shown_callback(ShowPopupCallback callback) { callback.Run(host.get()); }
  void Start() {}
  std::unique_ptr<extensions::ExtensionViewHost> host;
  content::WebContents page;
};
std::map<content::WebContents*, std::unique_ptr<HostedView>>& Views() {
  static std::map<content::WebContents*, std::unique_ptr<HostedView>> views;
  return views;
}

@@POPUPS@@
}

using ardiacore::ExtensionViewKind;
enum Exit { kClosing, kNoTab, kNotAnExtension, kExtensionOff, kNotInIncognito, kNoHost, kNone };
enum Event { kFailed, kTimedOut, kNewerCall };
constexpr Exit kExits[] = {kClosing, kNoTab, kNotAnExtension, kExtensionOff, kNotInIncognito, kNoHost};

int Call(Browser& browser, const std::string& extension, const std::string& name) {
  std::string error;
  ShowPopupCallback answer = Hear(name);
  assert(ardiacore::OpenActionPopup(browser, {extension}, answer, &error) == true);
  return ardiacore::asked;
}

bool Open(Browser* browser, Exit exit, int request, ExtensionViewKind kind = ExtensionViewKind::kPopup) {
  if (browser) {
    browser->closing = exit == kClosing;
    browser->has_tab = exit != kNoTab;
    browser->profile->incognito = exit == kNotInIncognito;
  }
  extension_enabled = exit != kExtensionOff;
  host_made = exit != kNoHost;
  const bool opened = ardiacore::OpenExtensionView(browser, GURL{exit != kNotAnExtension}, kind, request);
  if (browser) browser->has_tab = true;
  return opened;
}

void Reset() {
  ardiacore::Pending().reset();
  ardiacore::Views().clear();
  heard.clear();
}

int main() {
  using Heard = std::vector<std::string>;
  Profile profile;
  Browser window{&profile};
  for (Exit exit : kExits) {
    std::vector<Event> order{kFailed, kTimedOut, kNewerCall};
    do {
      Reset();
      const int first = Call(window, "alpha", "first");
      for (Event event : order) {
        if (event == kFailed) {
          assert(!Open(&window, exit, first));
        } else if (event == kNewerCall) {
          Call(window, "alpha", "second");
        } else if (time_out && ardiacore::Pending()->request() == first) {
          const auto run = time_out;
          run();
        }
        assert(heard == Heard{"first failed"});
      }
      assert(ardiacore::Pending());
    } while (std::next_permutation(order.begin(), order.end()));

    for (bool another_between : {false, true}) {
      for (Exit first_exit : {exit, kNone}) {
        for (Exit last_exit : {exit, kNone}) {
          for (bool last_comes_first : {false, true}) {
            Reset();
            const int first = Call(window, "alpha", "first");
            Heard expected{"first failed"};
            if (another_between) {
              Call(window, "beta", "between");
              expected.push_back("between failed");
            }
            const int last = Call(window, "alpha", "last");
            assert(heard == expected);
            if (!last_comes_first) {
              assert(Open(&window, first_exit, first) == (first_exit == kNone));
              assert(heard == expected && ardiacore::Pending());
            }
            assert(Open(&window, last_exit, last) == (last_exit == kNone));
            expected.push_back(last_exit == kNone ? "last shown" : "last failed");
            assert(heard == expected && !ardiacore::Pending());
            if (last_comes_first) Open(&window, first_exit, first);
            assert(heard == expected);
          }
        }
      }
    }

    Reset();
    const int request = Call(window, "alpha", "call");
    assert(!Open(&window, exit, request, ExtensionViewKind::kSidePanel) && !Open(&window, exit, 0));
    assert(heard.empty() && ardiacore::Pending());
    ardiacore::Pending()->OnBrowserClosed(&window);
    std::exchange(posted, {}).front()();
    assert(heard == Heard{"call failed"} && !ardiacore::Pending());
    assert(!Open(&window, exit, request) && heard.size() == 1);

    Call(window, "alpha", "call");
    assert(!Open(nullptr, exit, ardiacore::asked) && heard.size() == 2);
  }
  Reset();
  Call(window, "alpha", "call");
  assert(Open(&window, kNone, 0) && heard == Heard{"call shown"} && !ardiacore::Pending());
  ardiacore::Views().clear();
}
