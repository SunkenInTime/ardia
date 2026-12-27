import pathlib
import tempfile
import unittest

from support import LINUX, compile_and_run

PROGRAM = r"""
#include <cassert>
#include <cstdint>
#include <cstdio>
#include <map>
#include <string>
#include <utility>
#include <vector>

struct Browser;
namespace content {
struct WebContents {
  std::string key;
  bool held = false;
  Browser* browser = nullptr;
};
}
namespace ardia { inline bool HasOwnVisibleCapture(content::WebContents* contents) { return contents->held; } }

bool g_wayland = false;
bool IsRunningOnWayland() { return g_wayland; }

struct Compositor {
  bool visible = false;
  bool IsVisible() const { return visible; }
  void SetVisible(bool now) { visible = now; }
  void ScheduleFullRedraw() { assert(visible); }
};
struct TabStripModel {
  std::vector<content::WebContents*> tabs;
  int count() const { return static_cast<int>(tabs.size()); }
  content::WebContents* GetWebContentsAt(int index) { return tabs[index]; }
};
namespace views {
struct DesktopWindowTreeHostPlatform {
  Compositor layers;
  bool window_visible = false;
  bool paused = false;
  Compositor* compositor() { return &layers; }
  void SetPagePaused(bool now) {
    if (paused == now || (now && !layers.visible)) return;
    paused = now;
    layers.SetVisible(!now);
    if (!now) layers.ScheduleFullRedraw();
  }
  bool IsVisible() const { return window_visible; }
  void ShowInactive() { window_visible = true; layers.SetVisible(true); }
  void Hide() { window_visible = false; layers.SetVisible(false); }
};
}
struct Browser {
  TabStripModel model;
  views::DesktopWindowTreeHostPlatform window;
  bool attached = false;
  TabStripModel* GetTabStripModel() { return &model; }
  views::DesktopWindowTreeHostPlatform* GetWindow() { return &window; }
};
struct HostedBrowser {
  std::string shown;
  uint64_t parent = 1;
  int focus_generation = 0;
  bool app_owned_placement = false;
  bool drawn_for_cli_hold = false;
};
Browser* g_x11_page = nullptr;
uint32_t X11WindowOf(Browser* browser) { g_x11_page = browser; return 7; }
void HideX11PageWindow(uint32_t, bool) { g_x11_page->window.Hide(); }
void HideWaylandPage(Browser* browser, bool detach) { if (detach && browser->window.IsVisible()) browser->window.Hide(); }

struct Host;
Host& TheHost();
struct Host {
  std::map<Browser*, HostedBrowser> hosted_;
  std::map<uint64_t, std::string> keyboard_wanted_;
  std::vector<content::WebContents*> all;
  bool library_stopped_ = false;
  static views::DesktopWindowTreeHostPlatform* PageWindowHost(Browser* browser) { return &browser->window; }
  static void ReleaseBrowserCapture(Browser*) {}
  void NoteShownTabLeft(Browser*, content::WebContents*) {}
  Browser* BrowserOf(content::WebContents* contents) { return contents->browser; }
  bool AttachedToApp(Browser* browser) const { return browser->attached; }
  content::WebContents* FindTab(const std::string& key) {
    for (auto* tab : all) if (!key.empty() && tab->key == key) return tab;
    return nullptr;
  }
METHODS
};
Host* g_host = nullptr;
Host& TheHost() { return *g_host; }

void Leave(Host& host, content::WebContents& tab) {
  Browser* from = tab.browser;
  if (host.hosted_[from].shown == tab.key) host.HidePage(from, host.hosted_[from], false);
  std::erase(from->model.tabs, &tab);
  tab.browser = nullptr;
  host.SyncCliHoldOf(from);
}

int main() {
  constexpr int kSteps = 6;
  constexpr int kChoices = 7;
  int orders = 1;
  for (int step = 0; step < kSteps; ++step) orders *= kChoices;
  int checked = 0;
  for (bool wayland : {false, true}) {
    g_wayland = wayland;
    for (bool app_owned : {false, true}) {
      for (int order = 0; order < orders; ++order) {
        Host host;
        g_host = &host;
        Browser first, second;
        content::WebContents moving{"moving", false, &first}, closing{"closing", false, &first};
        content::WebContents stays{"stays", false, &first}, other{"other", false, &second};
        first.model.tabs = {&moving, &closing, &stays};
        second.model.tabs = {&other};
        host.all = {&moving, &closing, &stays, &other};
        for (Browser* browser : {&first, &second}) host.hosted_[browser].app_owned_placement = app_owned;
        HostedBrowser& hosted = host.hosted_[&first];
        for (int step = 0, rest = order; step < kSteps; ++step, rest /= kChoices) {
          const int choice = rest % kChoices;
          if (choice < 2) {
            content::WebContents& tab = choice == 0 ? moving : closing;
            if (tab.browser) {
              tab.held = !tab.held;
              Host::OnCliHoldChanged(&tab, tab.held);
            }
          } else if (choice == 2 && hosted.shown.empty()) {
            first.window.ShowInactive();
            first.window.SetPagePaused(false);
            first.attached = wayland && app_owned;
            hosted.shown = first.model.tabs[0]->key;
            hosted.drawn_for_cli_hold = false;
          } else if (choice == 3 && !hosted.shown.empty()) {
            host.HidePage(&first, hosted, false);
          } else if (choice == 4 && first.attached) {
            first.attached = false;
            host.SyncCliHoldOf(&first);
          } else if (choice == 5) {
            Browser* target = moving.browser == &first ? &second : &first;
            Leave(host, moving);
            moving.browser = target;
            target->model.tabs.push_back(&moving);
            host.SyncCliHoldOf(target);
          } else if (choice == 6 && closing.browser) {
            Leave(host, closing);
          }
          for (Browser* browser : {&first, &second}) {
            const HostedBrowser& state = host.hosted_[browser];
            bool held = false;
            for (auto* tab : browser->model.tabs) held = held || tab->held;
            const bool wanted = !state.shown.empty() || (held && !browser->attached);
            assert(browser->window.layers.visible == wanted);
            assert(!wanted || !browser->window.paused);
            assert(!state.drawn_for_cli_hold || (held && state.shown.empty()));
          }
          ++checked;
        }
      }
    }
  }
  assert(checked == 4 * orders * kSteps);
  std::puts("ok");
}
"""


def body(text, start, end):
    begin = text.index(start)
    return text[begin:text.index(end, begin)]


class CliHoldTests(unittest.TestCase):
    host = (LINUX / 'ac_linux_app_host.cc').read_text()

    def test_a_hidden_page_draws_exactly_while_the_command_line_holds_it(self):
        methods = ''.join((
            body(self.host, '  static void OnCliHoldChanged(', '  bool AttachedToApp('),
            body(self.host, '  void SyncCliHold(', '  void NoteShownTabLeft('),
            body(self.host, '  void HidePage(', '  bool PlacePage('),
        ))
        with tempfile.TemporaryDirectory(prefix='ardia-cli-hold-') as directory:
            source = pathlib.Path(directory) / 'hold.cc'
            source.write_text(PROGRAM.replace('METHODS', methods))
            self.assertEqual(compile_and_run(self, 'cli-hold', [source]), 'ok\n')

    def test_every_change_that_can_start_or_end_the_drawing_is_followed(self):
        self.assertEqual(self.host.count('ardia::SetCliVisibleHoldObserver(&LinuxAppHost::OnCliHoldChanged);'), 1)
        stops = self.host.split('TheLifecycle().FinishStop();\n')[1:]
        self.assertEqual(len(stops), 2)
        for stop in stops:
            self.assertTrue(stop.startswith('    ardia::SetCliVisibleHoldObserver(nullptr);\n'))
        moved = body(self.host, '  bool PlaceTabInParent(', '  void ApplyPageHoles(')
        self.assertIn('      current->second.parent = parent;\n      SyncCliHoldOf(from);\n', moved)
        self.assertIn('    SyncCliHoldOf(target);\n    return true;\n', moved)
        self.assertIn('app_attached_pages_.erase(found);\n      SyncCliHoldOf(HostedBrowserWithSurface(*view));\n',
                      body(self.host, '  void NoteAppAttachedPage(', '  Browser* HostedBrowserWithSurface('))


if __name__ == '__main__':
    unittest.main()
