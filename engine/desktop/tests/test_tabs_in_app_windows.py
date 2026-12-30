import os
import pathlib
import shutil
import subprocess
import tempfile
import unittest

REPO = pathlib.Path(__file__).resolve().parents[3]
CORE = REPO / 'engine/desktop/src/ardia/desktop/ac_desktop_host_core.cc'
LINUX = REPO / 'engine/linux/src/ardia/linux/ac_linux_app_host.cc'
WINDOWS = REPO / 'engine/windows/src/ardia/win/host.cc'
LINKS = WINDOWS.parent / 'page_links.cc'
LINKS_SESSION = WINDOWS.parent / 'page_links_session.cc'

PRELUDE = r'''
#include "ardia/desktop/ac_desktop_extension_view_policy.h"
#include <algorithm>
#include <cassert>
#include <cstdint>
#include <cstdio>
#include <functional>
#include <map>
#include <memory>
#include <set>
#include <string>
#include <vector>

constexpr int FROM_HERE = 0;
namespace base {
template <typename T> class RepeatingCallback;
template <typename R, typename... A>
class RepeatingCallback<R(A...)> {
 public:
  template <typename F> RepeatingCallback(F f) : f_(std::move(f)) {}
  R Run(A... args) const { return f_(args...); }
  explicit operator bool() const { return !!f_; }
 private:
  std::function<R(A...)> f_;
};
template <typename T> T* Unretained(T* t) { return t; }
template <typename F, typename T>
auto BindRepeating(F f, T* self) {
  return [f, self](auto&&... args) { return std::invoke(f, self, std::forward<decltype(args)>(args)...); };
}
template <typename F, typename T, typename... A>
auto BindOnce(F f, T* self, A... args) { return [=] { std::invoke(f, self, args...); }; }
struct SingleThreadTaskRunner {
  static SingleThreadTaskRunner* GetCurrentDefault() { static SingleThreadTaskRunner r; return &r; }
  template <typename F> void PostTask(int, F) {}
};
}

namespace content { struct WebContents; }
struct TabStripModel;
enum class TabRemovedReason { kDeleted, kInsertedIntoOtherTabStrip };
struct TabStripModelChange {
  enum Type { kInserted, kRemoved, kReplaced };
  struct InsertedTab { content::WebContents* contents; int index; };
  struct RemovedTab { content::WebContents* contents; TabRemovedReason remove_reason; };
  struct Insert { std::vector<InsertedTab> contents; } insert;
  struct Remove { std::vector<RemovedTab> contents; } remove;
  struct Replace { content::WebContents* old_contents; content::WebContents* new_contents; } replace;
  Type kind;
  Type type() const { return kind; }
  const Insert* GetInsert() const { return &insert; }
  const Remove* GetRemove() const { return &remove; }
  const Replace* GetReplace() const { return &replace; }
};
struct TabStripSelectionChange { content::WebContents* new_contents = nullptr; };
struct TabStripModelObserver {
  virtual ~TabStripModelObserver() = default;
  virtual void OnTabStripModelChanged(TabStripModel*, const TabStripModelChange&, const TabStripSelectionChange&) = 0;
};
struct TabStripModel {
  std::vector<content::WebContents*> tabs;
  std::vector<TabStripModelObserver*> observers;
  int count() const { return static_cast<int>(tabs.size()); }
  bool empty() const { return tabs.empty(); }
  content::WebContents* GetWebContentsAt(int i) const { return tabs[i]; }
  void AddObserver(TabStripModelObserver* o) {
    assert(std::find(observers.begin(), observers.end(), o) == observers.end());
    observers.push_back(o);
  }
};
struct Profile {};
Profile profile;
struct BrowserWindowInterface {
  enum Type { TYPE_NORMAL, TYPE_POPUP, TYPE_APP, TYPE_DEVTOOLS };
  Type type = TYPE_NORMAL;
  TabStripModel model;
  Type GetType() const { return type; }
  Profile* GetProfile() { return &profile; }
  TabStripModel* GetTabStripModel() { return &model; }
  BrowserWindowInterface* GetWeakPtr() { return this; }
};
using Browser = BrowserWindowInterface;
struct BrowserCollectionObserver {
  virtual ~BrowserCollectionObserver() = default;
  virtual void OnBrowserCreated(BrowserWindowInterface*) = 0;
};

struct DesktopTabObserver;
namespace content {
struct WebContents { std::unique_ptr<DesktopTabObserver> observer; bool alive = true; int shown = -1; int id = 0; };
}
std::map<std::string, int> g_closed;
struct DesktopTabObserver {
  std::string key_;
  bool by_host = false;
  static DesktopTabObserver* FromWebContents(content::WebContents* c) { return c->observer.get(); }
  static int TabIdOf(content::WebContents* c) { return c->id; }
  const std::string& key() const { return key_; }
  bool closed_by_host() const { return by_host; }
  void set_closed_by_host() { by_host = true; }
  void ReleaseKey(bool notify = false);
};
namespace ardiacore {
void ForgetTabShownByHost(content::WebContents* c) { c->shown = -1; }
}

std::vector<Browser*> g_browsers;
struct DesktopHostCore {
  std::map<std::string, content::WebContents*> tabs_;
  std::map<int, int> offers_;
  std::set<Browser*> foreign_, popup_browsers_;
  bool creating_browser_ = false;
  content::WebContents* closing_tab_by_host_ = nullptr;
  static Browser* BrowserOf(content::WebContents* c) {
    for (Browser* b : g_browsers)
      if (std::find(b->model.tabs.begin(), b->model.tabs.end(), c) != b->model.tabs.end()) return b;
    return nullptr;
  }
  content::WebContents* FindTab(const std::string& key) const {
    auto found = tabs_.find(key);
    return found == tabs_.end() ? nullptr : found->second;
  }
  bool creating_tab() const { return false; }
  bool moving_tab() const { return false; }
  bool HandleBrowserCreated(BrowserWindowInterface*, TabStripModelObserver*);
  void ReleaseTabsInApp(TabStripModel*, base::RepeatingCallback<void(content::WebContents*, const std::string&)>);
  void HandleTabRemoved(Browser*, const TabStripModelChange::Remove&, base::RepeatingCallback<void(Browser*, const std::string&)>);
};
void DesktopTabObserver::ReleaseKey(bool notify) {
  if (notify) {
    ++g_closed[key_];
  }
  key_.clear();
}
__CORE__

struct ExtensionWindows { std::vector<content::WebContents*> hidden; void TabHidden(content::WebContents* c) { hidden.push_back(c); } };
'''

LINUX_HOST = r'''
using AppTabObserver = DesktopTabObserver;
struct LinuxPageChannel {
  int let_go = 0;
  static std::map<content::WebContents*, LinuxPageChannel>& All() { static std::map<content::WebContents*, LinuxPageChannel> all; return all; }
  static LinuxPageChannel* FromWebContents(content::WebContents* c) { return &All()[c]; }
  void LetGo() { ++let_go; }
};
struct LinuxAppHost : TabStripModelObserver, BrowserCollectionObserver {
  void SyncCliHoldOf(Browser*) {}
  struct HostedBrowser { int parent = 1; std::string owner_key, shown; };
  std::map<Browser*, HostedBrowser> hosted_;
  std::map<int, Browser*> extension_view_browsers_;
  DesktopHostCore core_;
  ExtensionWindows extension_windows_;
  int offered = 0;
  Browser* OwnerOf(TabStripModel* m) { for (auto& [b, h] : hosted_) if (&b->model == m) return b; return nullptr; }
  content::WebContents* FindTab(const std::string& key) { return core_.FindTab(key); }
  void HidePage(Browser*, HostedBrowser& hosted, bool to_root) {
    assert(!to_root);
    if (content::WebContents* c = FindTab(hosted.shown)) c->shown = 0;
    hosted.shown.clear();
  }
  void DetachPageChannel(content::WebContents*) {}
  void ReplaceTabContents(Browser*, content::WebContents*, content::WebContents*) {}
  void NoteOpenedTab(Browser*, TabStripModel*, content::WebContents*, int, bool) { ++offered; }
  void ParkBrowser(Browser*) {}
  __HOST__
};
using HostUnderTest = LinuxAppHost;
void CheckHost(HostUnderTest& host, content::WebContents* moved, const std::string& key) {
  assert(LinuxPageChannel::FromWebContents(moved)->let_go > 0);
  for (auto& [b, h] : host.hosted_) assert(h.owner_key != key);
}
void SetOwner(HostUnderTest& host, Browser* b, const std::string& key) { host.hosted_[b].owner_key = key; }
'''

WINDOWS_HOST = r'''
using TabState = DesktopTabObserver;
struct PageLinks {
  static std::map<content::WebContents*, int>& Refreshed() { static std::map<content::WebContents*, int> all; return all; }
  static void Refresh(content::WebContents* c) { assert(c->observer->key().empty()); ++Refreshed()[c]; }
};
bool IsWindow(int window) { return window != 0; }
bool WindowOf(BrowserWindowInterface*) { return true; }
struct Host : TabStripModelObserver {
  struct Hosted { int parent = 1; std::string shown; };
  std::map<Browser*, Hosted> hosted_;
  std::map<int, Browser*> extension_view_browsers_;
  DesktopHostCore core_;
  ExtensionWindows extension_windows_;
  int offered = 0;
  struct Weak { Host* host; Host* GetWeakPtr() { return host; } } weak_factory_{this};
  Browser* OwnerOf(TabStripModel* m) { for (auto& [b, h] : hosted_) if (&b->model == m) return b; return nullptr; }
  void Hide(Browser*, Hosted& hosted) {
    if (content::WebContents* c = core_.FindTab(hosted.shown)) c->shown = 0;
    hosted.shown.clear();
  }
  void WatchAutoplay(content::WebContents*) {}
  void CloseSparePages() {}
  void NoteOpened(Browser*, TabStripModel*, content::WebContents*, int, bool) { ++offered; }
  void ReleaseTabsInApp(TabStripModel* model);
  void LetGoOfMovedTab(content::WebContents* contents, const std::string& key);
  void OnTabStripModelChanged(TabStripModel*, const TabStripModelChange&, const TabStripSelectionChange&) override;
  void Park(Browser*) {}
  void ParkForeign(Browser*) {}
  void NoteExtensionViewBrowser(Browser*);
  void OnBrowserCreated(BrowserWindowInterface* browser);
};
__HOST__
using HostUnderTest = Host;
void CheckHost(HostUnderTest&, content::WebContents* moved, const std::string&) { assert(PageLinks::Refreshed()[moved] > 0); }
void SetOwner(HostUnderTest&, Browser*, const std::string&) {}
'''

WALK = r'''
enum Step { kFirstWindow, kSecondWindow, kOldApp, kNewApp, kAppBornWithTab, kPageCloses, kSidebarCloses, kSteps };

struct World {
  HostUnderTest host;
  std::vector<std::unique_ptr<Browser>> owned;
  Browser *first, *second, *app;
  content::WebContents pages[2];
  std::string keys[2] = {"a", "b"};

  Browser* Add(Browser::Type type) {
    owned.push_back(std::make_unique<Browser>());
    owned.back()->type = type;
    g_browsers.push_back(owned.back().get());
    return owned.back().get();
  }
  World() {
    g_browsers.clear();
    g_closed.clear();
    first = Add(Browser::TYPE_NORMAL);
    second = Add(Browser::TYPE_NORMAL);
    app = Add(Browser::TYPE_APP);
    for (Browser* b : {first, second}) {
      host.hosted_[b];
      b->model.AddObserver(&host);
    }
    host.OnBrowserCreated(app);
    for (int i = 0; i < 2; ++i) {
      pages[i].id = i + 1;
      pages[i].observer = std::make_unique<DesktopTabObserver>();
      pages[i].observer->key_ = keys[i];
      host.core_.tabs_[keys[i]] = &pages[i];
      first->model.tabs.push_back(&pages[i]);
    }
    Show(first, 0);
  }
  void Show(Browser* b, int page) {
    host.hosted_[b].shown = keys[page];
    SetOwner(host, b, keys[page]);
    pages[page].shown = 1;
  }
  static void Tell(Browser* b, const TabStripModelChange& change) {
    for (TabStripModelObserver* o : std::vector(b->model.observers)) o->OnTabStripModelChanged(&b->model, change, {});
  }
  void Take(int page, TabRemovedReason why) {
    Browser* from = DesktopHostCore::BrowserOf(&pages[page]);
    std::erase(from->model.tabs, &pages[page]);
    TabStripModelChange change{};
    change.kind = TabStripModelChange::kRemoved;
    change.remove.contents = {{&pages[page], why}};
    Tell(from, change);
  }
  void Move(int page, Browser* to) {
    if (DesktopHostCore::BrowserOf(&pages[page]) == to) return;
    Take(page, TabRemovedReason::kInsertedIntoOtherTabStrip);
    to->model.tabs.push_back(&pages[page]);
    TabStripModelChange change{};
    change.kind = TabStripModelChange::kInserted;
    change.insert.contents = {{&pages[page], to->model.count() - 1}};
    Tell(to, change);
  }
  void Do(int page, int step) {
    content::WebContents& contents = pages[page];
    if (step == kSidebarCloses) {
      if (content::WebContents* found = host.core_.FindTab(keys[page])) {
        assert(found == &contents);
        Take(page, TabRemovedReason::kDeleted);
        contents.alive = false;
      }
      return;
    }
    if (!contents.alive) return;
    if (step == kPageCloses) {
      Take(page, TabRemovedReason::kDeleted);
      contents.alive = false;
    } else if (step == kAppBornWithTab) {
      Take(page, TabRemovedReason::kInsertedIntoOtherTabStrip);
      Browser* born = Add(Browser::TYPE_APP);
      born->model.tabs.push_back(&contents);
      host.OnBrowserCreated(born);
    } else if (step == kNewApp) {
      Browser* born = Add(Browser::TYPE_APP);
      host.OnBrowserCreated(born);
      Move(page, born);
    } else if (step == kOldApp) {
      Move(page, app);
    } else {
      Browser* from = DesktopHostCore::BrowserOf(&contents);
      Browser* to = step == kFirstWindow ? first : second;
      const bool ours = host.core_.FindTab(keys[page]) == &contents;
      if (ours && from != to && host.hosted_[from].shown == keys[page]) host.hosted_[from].shown.clear();
      Move(page, to);
      if (ours) Show(to, page);
    }
  }
  void Check(const bool (&left)[2]) {
    for (int i = 0; i < 2; ++i) {
      const bool ours = pages[i].alive && !left[i];
      assert((host.core_.FindTab(keys[i]) == &pages[i]) == ours);
      assert(g_closed[keys[i]] == (ours ? 0 : 1));
      for (auto& [b, h] : host.hosted_) assert(ours || h.shown != keys[i]);
      if (pages[i].alive && left[i]) {
        assert(pages[i].observer->key().empty() && !pages[i].observer->closed_by_host());
        assert(pages[i].shown == -1);
        CheckHost(host, &pages[i], keys[i]);
      }
    }
  }
};

void CheckPopupsAfterAppTransfer() {
  for (int step : {kOldApp, kNewApp, kAppBornWithTab}) {
    World world;
    world.Move(1, world.second);
    auto popup = [&](int page) {
      auto* contents = world.host.core_.FindTab(world.keys[page]);
      auto* owner = DesktopHostCore::BrowserOf(contents);
      world.host.NoteExtensionViewBrowser(owner);
      return ardia::desktop::ExtensionViewBrowser(
          world.host.hosted_, world.host.extension_view_browsers_, 1, &profile,
          world.keys[page], owner, true);
    };
    assert(!popup(1));
    assert(popup(0) == world.first);
    world.Do(0, step);
    assert(popup(1) == world.second);
    assert(!popup(0));
    world.Do(0, kSidebarCloses);
    assert(world.pages[0].alive);
    assert(g_closed[world.keys[0]] == 1);
    world.Show(world.second, 1);
    assert(popup(1) == world.second);
  }
}

int main() {
  CheckPopupsAfterAppTransfer();
  constexpr int kDepth = 4, kMoves = kSteps * 2;
  int walks = 1, moved_back = 0;
  for (int i = 0; i < kDepth; ++i) walks *= kMoves;
  for (int walk = 0; walk < walks; ++walk) {
    World world;
    bool left[2] = {false, false};
    for (int i = 0, rest = walk; i < kDepth; ++i, rest /= kMoves) {
      const int page = rest % 2, step = rest % kMoves / 2;
      const bool was_alive = world.pages[page].alive;
      const int offered = world.host.offered;
      const Browser* target = step == kFirstWindow ? world.first : step == kSecondWindow ? world.second : nullptr;
      const bool returns = was_alive && left[page] && target && DesktopHostCore::BrowserOf(&world.pages[page]) != target;
      world.Do(page, step);
      if (was_alive && (step == kOldApp || step == kNewApp || step == kAppBornWithTab)) left[page] = true;
      if (step == kSidebarCloses && left[page]) assert(world.pages[page].alive == was_alive);
      assert(world.host.offered == offered + returns);
      moved_back += returns;
      world.Check(left);
    }
  }
  assert(moved_back > 1000);
  std::puts("ok");
}
'''


KEYS = r'''
#include <cassert>
#include <cstdio>
#include <map>
#include <optional>
#include <set>
#include <string>
#include <vector>
namespace base {
struct DictValue {
  std::string text;
  void Set(const std::string& key, const std::string& value) { text += key + "=" + value + ";"; }
  void Set(const std::string&, bool) {}
};
std::optional<std::string> WriteJson(const DictValue& value) { return value.text; }
}
namespace content {
struct RenderFrameHost { int id; std::string config; int GetGlobalId() const { return id; } };
struct WebContents {
  std::vector<RenderFrameHost*> frames;
  std::string key;
  template <typename F> void ForEachRenderFrameHost(F f) { for (RenderFrameHost* frame : frames) f(frame); }
};
}
struct TabState {
  std::string key_;
  const std::string& key() const { return key_; }
  static TabState* FromWebContents(content::WebContents* c) { static std::map<content::WebContents*, TabState> all; all[c].key_ = c->key; return &all[c]; }
};
struct LinkKeys { std::string peek = "shift", split = "altShift"; std::set<std::string> other_site_pages; };
LinkKeys& Keys() { static LinkKeys keys; return keys; }
std::string SplitLinkKey() { return Keys().split; }
int& ConfigGeneration() { static int generation = 0; return generation; }
bool ScriptableDocument(content::RenderFrameHost*) { return true; }
struct Agent {
  content::RenderFrameHost* frame;
  explicit operator bool() const { return frame; }
  Agent* operator->() { return this; }
  void Configure(const std::string& json) { frame->config = json; }
  void Sync(const std::string& json, bool) { frame->config = json; }
};
Agent AgentFor(content::RenderFrameHost* frame) { return {frame}; }
struct PageLinks {
  content::WebContents* contents_;
  int last_pushed_config_ = -1;
  std::string last_pushed_key_;
  std::set<int> frames_;
  static std::map<content::WebContents*, PageLinks*>& All() { static std::map<content::WebContents*, PageLinks*> all; return all; }
  explicit PageLinks(content::WebContents* c) : contents_(c) { All()[c] = this; }
  static PageLinks* FromWebContents(content::WebContents* c) { return All().contains(c) ? All()[c] : nullptr; }
  content::WebContents& GetWebContents() { return *contents_; }
  static void Refresh(content::WebContents* contents);
  std::string PageKey();
  bool PeeksOtherSites();
  std::string ConfigJson();
  bool ConfigCurrent();
  std::string SnapshotConfig();
  void PushConfig();
  void SyncAllFrames(bool rebind = false);
  void FrameCommitted(content::RenderFrameHost* frame, bool restored);
};
__LINKS__
int main() {
  content::RenderFrameHost first{1, ""}, second{2, ""}, third{3, ""};
  content::WebContents page{{&first}, "tab"}, stranger{{}, ""};
  PageLinks links(&page);
  links.SyncAllFrames(true);
  page.frames = {&second};
  links.FrameCommitted(&second, false);
  links.SyncAllFrames();
  for (auto* frame : {&first, &second}) assert(frame->config.find("modifier=shift") != std::string::npos);
  page.key.clear();
  PageLinks::Refresh(&stranger);
  PageLinks::Refresh(&page);
  assert(second.config == "{}" && first.config != "{}");
  page.frames = {&first};
  links.FrameCommitted(&first, true);
  assert(first.config == "{}");
  page.frames = {&third};
  links.SyncAllFrames(true);
  assert(third.config == "{}");
  page.key = "back";
  links.FrameCommitted(&third, false);
  assert(third.config.find("modifier=shift") != std::string::npos);
  std::puts("ok");
}
'''


def body(source, signature):
    start = source.index(signature)
    depth, end = 1, source.index('{', start) + 1
    while depth:
        depth += (source[end] == '{') - (source[end] == '}')
        end += 1
    return source[start:end]


class TabsInAppWindowsTests(unittest.TestCase):
    def run_program(self, source):
        with tempfile.TemporaryDirectory(prefix='ardia-app-windows-') as directory:
            program = pathlib.Path(directory) / 'program.cc'
            program.write_text(source)
            binary = program.with_suffix('')
            subprocess.run([os.environ.get('CXX', 'c++'), '-std=c++20', '-O1', '-g', '-Wall', '-Wextra', '-fsanitize=address,undefined',
                            '-I', str(REPO / 'engine/desktop/src'),
                            str(program), '-o', str(binary)], check=True, text=True, timeout=180)
            result = subprocess.run([str(binary)], text=True, timeout=120, capture_output=True, env={**os.environ, 'UBSAN_OPTIONS': 'halt_on_error=1'})
        self.assertEqual((result.returncode, result.stdout), (0, 'ok\n'), result.stderr)

    def walk(self, host, source, signatures):
        core = CORE.read_text()
        shared = '\n'.join(body(core, name) for name in (
            'bool DesktopHostCore::HandleBrowserCreated(', 'void DesktopHostCore::ReleaseTabsInApp(', 'void DesktopHostCore::HandleTabRemoved('))
        methods = '\n'.join(body(source.read_text(), name) for name in signatures)
        self.run_program(PRELUDE.replace('__CORE__', shared) + host.replace('__HOST__', methods) + WALK)

    @unittest.skipUnless(shutil.which(os.environ.get('CXX', 'c++')), 'no C++ compiler')
    def test_linux_lets_go_of_a_tab_once_an_app_window_has_it(self):
        self.walk(LINUX_HOST, LINUX, (
            '  void ReleaseTabsInApp(', '  void LetGoOfMovedTab(', '  void OnTabStripModelChanged(TabStripModel* tab_strip_model,',
            '  void OnBrowserCreated(BrowserWindowInterface* browser)', '  void NoteExtensionViewBrowser('))

    @unittest.skipUnless(shutil.which(os.environ.get('CXX', 'c++')), 'no C++ compiler')
    def test_windows_lets_go_of_a_tab_once_an_app_window_has_it(self):
        self.walk(WINDOWS_HOST, WINDOWS, (
            'void Host::ReleaseTabsInApp(', 'void Host::LetGoOfMovedTab(', 'void Host::OnTabStripModelChanged(',
            'void Host::OnBrowserCreated(', 'void Host::NoteExtensionViewBrowser('))

    @unittest.skipUnless(shutil.which(os.environ.get('CXX', 'c++')), 'no C++ compiler')
    def test_windows_takes_the_peek_keys_from_a_moved_page_and_from_its_cached_ones(self):
        links, session = LINKS.read_text(), LINKS_SESSION.read_text()
        methods = [body(links, f'{name}(') for name in ('std::string PageLinks::PageKey', 'bool PageLinks::PeeksOtherSites', 'void PageLinks::Refresh', 'std::string PageLinks::ConfigJson')]
        methods += [body(session, f'{name}(') for name in (
            'bool PageLinks::ConfigCurrent', 'std::string PageLinks::SnapshotConfig', 'void PageLinks::PushConfig', 'void PageLinks::SyncAllFrames', 'void PageLinks::FrameCommitted')]
        self.run_program(KEYS.replace('__LINKS__', '\n'.join(methods)))


if __name__ == '__main__':
    unittest.main()
