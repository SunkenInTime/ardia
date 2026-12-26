import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path
from support import REPO, between, compile_and_run, method

PATCH = REPO / 'engine/patches/chromium-desktop-hosted-closed-tabs.patch'
SERIES = REPO / 'engine/patches/series'
ACCEPTED = REPO / 'scripts/windows/engine/accepted-patches.txt'
HOST_CORE = REPO / 'engine/ardiacore-desktop/src/ardia/desktop/ac_desktop_host_core.cc'
HOST_CORE_HEADER = REPO / 'engine/ardiacore-desktop/src/ardia/desktop/ac_desktop_host_core.h'
LINUX_HOST = REPO / 'engine/ardiacore-linux/src/ardia/linux/ac_linux_host.cc'
HOOK_SOURCES = [REPO / 'engine/ardiacore-linux/src', REPO / 'engine/ardiacore-desktop/src',
                REPO / 'scripts/windows/engine/src']
TAB_HISTORY = REPO / 'engine/chromium/src/chrome/browser/ardia/ac_tab_restore_history.cc'
TAB_RESTORE = REPO / 'engine/chromium/src/chrome/browser/ardia/ac_tab_restore.cc'
WINDOW_OPS = REPO / 'engine/ardiacore-desktop/src/ardia/desktop/ac_desktop_window_ops.cc'
WINDOWS_MAIN = REPO / 'scripts/windows/engine/src/ardia/win/main.cc'
DELEGATE = 'chrome/browser/ui/browser_tab_strip_model_delegate.cc'

COMPANION_159 = '''}  // namespace

extern bool (*g_ardia_linux_is_companion)(const BrowserWindowInterface*);

namespace chrome {

////////////////////////////////////////////////////////////////////////////////
// BrowserTabStripModelDelegate, public:
'''
CREATE_HISTORICAL_TAB_159 = '''std::optional<SessionID> BrowserTabStripModelDelegate::CreateHistoricalTab(
    content::WebContents* contents) {
  if (!BrowserSupportsHistoricalEntries()) {
    return std::nullopt;
  }
  if (g_ardia_linux_is_companion && g_ardia_linux_is_companion(browser_) &&
      UnloadController::From(browser_)->is_attempting_to_close_browser()) {
    return std::nullopt;
  }

  sessions::TabRestoreService* service =
      TabRestoreServiceFactory::GetForProfile(browser_->GetProfile());

  // We only create historical tab entries for tabbed browser windows.
  if (service &&
      WindowFeatureController::From(browser_)->CanSupportWindowFeature(
          WindowFeatureController::WindowFeature::kFeatureTabStrip)) {
    return service->CreateHistoricalTab(
        sessions::ContentLiveTab::GetOrCreateForWebContents(contents),
        browser_->GetTabStripModel()->GetIndexOfWebContents(contents));
  }
  return std::nullopt;
}
'''

STUBS = r'''
#pragma once
#include <optional>
#define BUILDFLAG(flag) (ARDIA_STUB_##flag)
#define ARDIA_STUB_IS_LINUX ARDIA_STUB_LINUX
#define ARDIA_STUB_IS_WIN (!ARDIA_STUB_LINUX)
template <typename T>
class raw_ptr {
 public:
  raw_ptr(T* pointer) : pointer_(pointer) {}
  operator T*() const { return pointer_; }
  T* operator->() const { return pointer_; }
 private:
  T* pointer_;
};
struct SessionID {
  int id = 0;
};
namespace content {
class WebContents {};
}
class Profile {
 public:
  bool off_the_record = false;
  bool IsOffTheRecord() const { return off_the_record; }
};
class TabStripModel {
 public:
  int GetIndexOfWebContents(content::WebContents*) const { return 0; }
};
class BrowserWindowInterface {
 public:
  enum class Type { TYPE_NORMAL, TYPE_POPUP, TYPE_APP, TYPE_DEVTOOLS, TYPE_APP_POPUP };
  Type type = Type::TYPE_NORMAL;
  Profile* profile = nullptr;
  bool supports_tab_strip = false;
  bool closing = false;
  bool companion = false;
  TabStripModel model;
  Type GetType() const { return type; }
  Profile* GetProfile() const { return profile; }
  TabStripModel* GetTabStripModel() { return &model; }
};
class WindowFeatureController {
 public:
  enum class WindowFeature { kFeatureTabStrip };
  static WindowFeatureController* From(BrowserWindowInterface* browser) {
    static WindowFeatureController controller;
    controller.browser_ = browser;
    return &controller;
  }
  bool CanSupportWindowFeature(WindowFeature) const { return browser_->supports_tab_strip; }
 private:
  BrowserWindowInterface* browser_ = nullptr;
};
class UnloadController {
 public:
  static UnloadController* From(BrowserWindowInterface* browser) {
    static UnloadController controller;
    controller.browser_ = browser;
    return &controller;
  }
  bool is_attempting_to_close_browser() const { return browser_->closing; }
 private:
  BrowserWindowInterface* browser_ = nullptr;
};
namespace sessions {
class LiveTab {};
class ContentLiveTab : public LiveTab {
 public:
  static ContentLiveTab* GetOrCreateForWebContents(content::WebContents*) {
    static ContentLiveTab tab;
    return &tab;
  }
};
class TabRestoreService {
 public:
  int recorded = 0;
  std::optional<SessionID> CreateHistoricalTab(LiveTab*, int) {
    ++recorded;
    return SessionID{recorded};
  }
};
}
class TabRestoreServiceFactory {
 public:
  static sessions::TabRestoreService* GetForProfile(Profile*);
};
namespace chrome {
class BrowserTabStripModelDelegate {
 public:
  explicit BrowserTabStripModelDelegate(BrowserWindowInterface* browser) : browser_(browser) {}
  std::optional<SessionID> CreateHistoricalTab(content::WebContents* contents);
 private:
  bool BrowserSupportsHistoricalEntries() {
    return browser_->GetProfile() && !browser_->GetProfile()->IsOffTheRecord();
  }
  raw_ptr<BrowserWindowInterface> browser_;
};
}
'''

MAIN = r'''
#include <cstdio>
#include "stubs.h"

bool (*g_ardia_linux_is_companion)(const BrowserWindowInterface*) = nullptr;
bool g_ardia_linux_hosts_normal_windows = false;
bool g_ardia_win_hosts_normal_windows = false;

sessions::TabRestoreService g_service;
sessions::TabRestoreService* TabRestoreServiceFactory::GetForProfile(Profile*) { return &g_service; }

namespace {

void Hosts(bool hosted) {
  g_ardia_linux_hosts_normal_windows = hosted;
  g_ardia_win_hosts_normal_windows = hosted;
}

void Report(const char* name, BrowserWindowInterface& browser) {
  content::WebContents contents;
  chrome::BrowserTabStripModelDelegate delegate(&browser);
  const int before = g_service.recorded;
  const bool returned = delegate.CreateHistoricalTab(&contents).has_value();
  const bool recorded = g_service.recorded == before + 1;
  std::printf("%s %s\n", name, returned && recorded ? "kept" : (!returned && !recorded ? "dropped" : "torn"));
}

}

int main() {
  g_ardia_linux_is_companion = [](const BrowserWindowInterface* browser) { return browser->companion; };
  Profile regular;
  Profile private_profile;
  private_profile.off_the_record = true;

  BrowserWindowInterface page;
  page.profile = &regular;
  Hosts(true);
  Report("hosted-page", page);

  BrowserWindowInterface tabbed;
  tabbed.profile = &regular;
  tabbed.supports_tab_strip = true;
  Report("hosted-tabbed", tabbed);

  BrowserWindowInterface popup;
  popup.profile = &regular;
  popup.type = BrowserWindowInterface::Type::TYPE_POPUP;
  Report("hosted-popup", popup);

  BrowserWindowInterface app;
  app.profile = &regular;
  app.type = BrowserWindowInterface::Type::TYPE_APP;
  Report("hosted-app", app);

  BrowserWindowInterface devtools;
  devtools.profile = &regular;
  devtools.type = BrowserWindowInterface::Type::TYPE_DEVTOOLS;
  Report("hosted-devtools", devtools);

  BrowserWindowInterface private_page;
  private_page.profile = &private_profile;
  Report("hosted-private", private_page);

  BrowserWindowInterface companion;
  companion.profile = &regular;
  companion.companion = true;
  Report("hosted-companion-tab", companion);
  companion.closing = true;
  Report("hosted-companion-closing", companion);

  Hosts(false);
  Report("unhosted-page", page);
  Report("unhosted-tabbed", tabbed);
  return 0;
}
'''

EXPECTED = {
    'hosted-page': 'kept',
    'hosted-tabbed': 'kept',
    'hosted-popup': 'dropped',
    'hosted-app': 'dropped',
    'hosted-devtools': 'dropped',
    'hosted-private': 'dropped',
    'hosted-companion-tab': 'kept',
    'hosted-companion-closing': 'dropped',
    'unhosted-page': 'dropped',
    'unhosted-tabbed': 'kept',
}

AUTOMATION_STUBS = r'''
#include <cstdio>
#include <set>
class SessionID {};
namespace content {
class WebContents {};
}
namespace sessions {
class LiveTab {
 public:
  virtual ~LiveTab() = default;
};
class ContentLiveTab : public LiveTab {
 public:
  content::WebContents& GetWebContents() { return contents_; }
 private:
  content::WebContents contents_;
};
}
std::set<content::WebContents*> g_automation;
namespace ardiacore {
bool InAutomationWindow(content::WebContents* contents) { return g_automation.contains(contents); }
}
bool (*g_ardia_live_tab_skips_restore)(sessions::LiveTab* live_tab, SessionID* source) = nullptr;
namespace ardia::desktop {
namespace {
'''

AUTOMATION_MAIN = r'''
int main() {
  sessions::ContentLiveTab user_tab;
  sessions::ContentLiveTab agent_tab;
  g_automation.insert(&agent_tab.GetWebContents());
  ardia::desktop::SkipAutomationTabsInTabRestore();
  if (!g_ardia_live_tab_skips_restore) {
    return 1;
  }
  std::printf("%d %d %d\n", g_ardia_live_tab_skips_restore(&user_tab, nullptr),
              g_ardia_live_tab_skips_restore(&agent_tab, nullptr),
              g_ardia_live_tab_skips_restore(nullptr, nullptr));
  return 0;
}
'''

HISTORY_STUBS = r'''
#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <utility>
#include <vector>
namespace base {
using std::span;
class Pickle {
 public:
  static Pickle WithUnownedBuffer(std::span<const uint8_t> bytes) {
    Pickle pickle;
    pickle.bytes_.assign(bytes.begin(), bytes.end());
    return pickle;
  }
  void WriteInt(int value) {
    const auto* start = reinterpret_cast<const uint8_t*>(&value);
    bytes_.insert(bytes_.end(), start, start + sizeof(value));
  }
  const std::vector<uint8_t>& AsBytes() const { return bytes_; }
 private:
  std::vector<uint8_t> bytes_;
};
class PickleIterator {
 public:
  explicit PickleIterator(const Pickle& pickle) : bytes_(pickle.AsBytes()) {}
  bool ReadInt(int* value) {
    if (at_ + sizeof(*value) > bytes_.size()) {
      return false;
    }
    std::memcpy(value, bytes_.data() + at_, sizeof(*value));
    at_ += sizeof(*value);
    return true;
  }
 private:
  const std::vector<uint8_t>& bytes_;
  size_t at_ = 0;
};
std::string Base64Encode(const std::vector<uint8_t>& bytes) { return std::string(bytes.begin(), bytes.end()); }
std::optional<std::vector<uint8_t>> Base64Decode(std::string_view text) {
  return std::vector<uint8_t>(text.begin(), text.end());
}
}
namespace sessions {
struct SerializedNavigationEntry {
  int page = 0;
  void WriteToPickle(int, base::Pickle* pickle) const { pickle->WriteInt(page); }
  bool ReadFromPickle(base::PickleIterator* it) { return it->ReadInt(&page); }
};
}
'''

HISTORY_MAIN = r'''
int main() {
  const std::vector<sessions::SerializedNavigationEntry> pages = {{1}, {2}, {3}};
  for (int closed_at = 0; closed_at < 3; ++closed_at) {
    const auto tab = DecodeRestoredTabState(PackNavigations(closed_at, pages));
    std::printf("%d", tab ? tab->selected : -1);
    for (const auto& entry : tab ? tab->navigations : pages) {
      std::printf(" %d", entry.page);
    }
    std::printf("\n");
  }
  return 0;
}
'''


def series_steps():
    return [line.split() for line in SERIES.read_text().splitlines() if line.startswith('chromium ')]


class HostedClosedTabsTests(unittest.TestCase):
    def test_linux_and_windows_apply_the_patch_right_after_the_companion_patch(self):
        steps = series_steps()
        names = [step[1] for step in steps]
        at = names.index(PATCH.name)
        self.assertEqual(steps[at], ['chromium', PATCH.name, 'linux,win'])
        self.assertEqual(names.count(PATCH.name), 1)
        self.assertEqual(names[at - 1], 'chromium-linux-companion-browsers.patch')
        accepted = ACCEPTED.read_text().splitlines()
        self.assertEqual(accepted.count(PATCH.name), 1)
        self.assertEqual(accepted[accepted.index(PATCH.name) - 1], 'chromium-linux-companion-browsers.patch')

    def patched_delegate(self, directory):
        if shutil.which('git') is None:
            self.skipTest('git is unavailable')
        delegate = Path(directory) / DELEGATE
        delegate.parent.mkdir(parents=True)
        lines = ['#include "stubs.h"', 'namespace {'] + [''] * 89 + COMPANION_159.splitlines()
        lines += [''] * (228 - len(lines)) + CREATE_HISTORICAL_TAB_159.splitlines() + ['', '}']
        delegate.write_text('\n'.join(lines) + '\n')
        result = subprocess.run(['git', 'apply', '--whitespace=nowarn', '-C3', str(PATCH)], cwd=directory,
                                capture_output=True, text=True, timeout=30)
        self.assertEqual(result.returncode, 0, result.stderr)
        return delegate

    def test_the_patch_lands_on_the_companion_patched_chromium_159_delegate(self):
        with tempfile.TemporaryDirectory(prefix='ardia-hosted-closed-tabs-') as directory:
            patched = self.patched_delegate(directory).read_text()
        self.assertIn('#if BUILDFLAG(IS_LINUX)\nextern bool g_ardia_linux_hosts_normal_windows;\n'
                      '#elif BUILDFLAG(IS_WIN)\nextern bool g_ardia_win_hosts_normal_windows;\n#endif\n', patched)
        self.assertIn('  return hosts_normal_windows &&\n'
                      '         browser->GetType() == BrowserWindowInterface::Type::TYPE_NORMAL;\n', patched)
        self.assertIn('      (WindowFeatureController::From(browser_)->CanSupportWindowFeature(\n'
                      '           WindowFeatureController::WindowFeature::kFeatureTabStrip) ||\n'
                      '       ArdiaHostedTabbedBrowser(browser_))) {\n', patched)

    def test_hosted_page_browsers_keep_closed_tabs_on_linux_and_windows(self):
        for platform, linux in (('linux', 1), ('win', 0)):
            with self.subTest(platform=platform), tempfile.TemporaryDirectory(prefix='ardia-hosted-closed-tabs-') as directory:
                root = Path(directory)
                delegate = self.patched_delegate(directory)
                (root / 'stubs.h').write_text(f'#define ARDIA_STUB_LINUX {linux}\n' + STUBS)
                (root / 'main.cc').write_text(MAIN)
                output = compile_and_run(self, f'hosted-closed-tabs-{platform}', [delegate, root / 'main.cc'],
                                         extra_includes=[root])
                self.assertEqual(dict(line.split() for line in output.splitlines()), EXPECTED)

    def test_a_tab_closed_on_any_page_of_its_history_keeps_every_page_and_its_place(self):
        history, ops = TAB_HISTORY.read_text(), WINDOW_OPS.read_text()
        constants = [line for source in (history, ops) for line in source.splitlines()
                     if line.startswith(('constexpr int kNavigationStateVersion', 'constexpr int kMaxNavigationEntryBytes',
                                         'constexpr int kRestoredTabStateVersion', 'constexpr int kMaxRestoredTabEntries'))]
        self.assertEqual(len(constants), 4)
        decoded = between(ops, 'struct DecodedRestoredTab {', '};') + '};\n'
        self.assertIn('PackNavigations(tab.normalized_navigation_index(), tab.navigations)', TAB_RESTORE.read_text())
        with tempfile.TemporaryDirectory(prefix='ardia-closed-tab-history-') as directory:
            program = Path(directory) / 'history.cc'
            program.write_text(HISTORY_STUBS + '\n'.join(constants) + '\n' + decoded
                               + method(history, 'std::string PackNavigations(')
                               + method(ops, 'std::optional<DecodedRestoredTab> DecodeRestoredTabState(') + HISTORY_MAIN)
            output = compile_and_run(self, 'closed-tab-history', [program])
        self.assertEqual(output, '0 1 2 3\n1 1 2 3\n2 1 2 3\n')

    def test_linux_and_windows_keep_automation_tabs_out_of_tab_restore_like_the_mac(self):
        source = HOST_CORE.read_text()
        self.assertIn('void SkipAutomationTabsInTabRestore();\n', HOST_CORE_HEADER.read_text())
        live_tab = method(source, 'bool LiveTabInAutomationWindow(')
        install = method(source, 'void SkipAutomationTabsInTabRestore(')
        with tempfile.TemporaryDirectory(prefix='ardia-automation-tab-restore-') as directory:
            program = Path(directory) / 'automation.cc'
            program.write_text(AUTOMATION_STUBS + live_tab + '\n}\n' + install + '\n}\n' + AUTOMATION_MAIN)
            output = compile_and_run(self, 'automation-tab-restore', [program])
        self.assertEqual(output, '0 1 0\n')

    def test_every_linux_and_windows_launch_installs_the_automation_skip(self):
        start = method(LINUX_HOST.read_text(), 'void StartLinuxHost(')
        skip = start.index('  ardia::desktop::SkipAutomationTabsInTabRestore();\n')
        self.assertLess(skip, start.index('if (ardiacore::StartLinuxAppHost()) return;'))
        installers = sorted(path for root in HOOK_SOURCES for path in root.rglob('*.cc')
                            if 'g_ardia_live_tab_skips_restore =' in path.read_text())
        self.assertEqual(installers, [HOST_CORE])
        windows = WINDOWS_MAIN.read_text()
        self.assertIn('#include "ardia/desktop/ac_desktop_host_core.h"\n', windows)
        self.assertIn('  ardia::desktop::SkipAutomationTabsInTabRestore();\n', method(windows, 'void InstallWinAgentHooks('))
        self.assertEqual(windows.count('  InstallWinAgentHooks();\n'), 2)


if __name__ == '__main__':
    unittest.main()
