#!/usr/bin/env python3
import os
import pathlib
import re
import shutil
import subprocess
import tempfile
import unittest

REPO = pathlib.Path(__file__).resolve().parents[7]
LINUX = REPO / 'engine/ardiacore-linux/src/ardia/linux/ac_linux_app_host.cc'
WINDOWS = REPO / 'scripts/windows/engine/src/ardia/win/host.cc'

LISTED = r"""
#undef NDEBUG
#include <cassert>
#include <cstdint>
#include <functional>
#include <map>
#include <memory>
#include <set>
#include <vector>

namespace base {
template <typename T> using WeakPtr = T*;
}
struct Profile {
  Profile* GetWeakPtr() { return this; }
  static Profile* FromBrowserContext(Profile* profile) { return profile; }
};
namespace content {
struct WebContents {
  int id;
  Profile* profile;
  Profile* GetBrowserContext() { return profile; }
  WebContents* GetWeakPtr() { return this; }
};
}
namespace tabs {
struct TabInterface {
  content::WebContents* contents;
  content::WebContents* GetContents() { return contents; }
};
}
struct BrowserWindowInterface {
  uint64_t parent;
  std::vector<::tabs::TabInterface*> tabs;
  bool closing = false;
  bool IsDeleteScheduled() const { return closing; }
};
struct TabListInterface {
  std::vector<::tabs::TabInterface*> tabs;
  static TabListInterface* From(BrowserWindowInterface* browser) {
    static std::map<BrowserWindowInterface*, TabListInterface> lists;
    lists[browser].tabs = browser->tabs;
    return &lists[browser];
  }
  std::vector<::tabs::TabInterface*> GetAllTabs() { return tabs; }
};
std::vector<BrowserWindowInterface*> all;
struct GlobalBrowserCollection {
  static GlobalBrowserCollection* GetInstance() { static GlobalBrowserCollection one; return &one; }
  void ForEach(std::function<bool(BrowserWindowInterface*)> visit) {
    for (auto* browser : all) if (!visit(browser)) return;
  }
};
struct ExtensionTabUtil { static int GetTabId(content::WebContents* contents) { return contents->id; } };
struct SessionID { static bool IsValidValue(int id) { return id > 0; } };
namespace policy {
constexpr int kNoTab = -1;
struct HostedTab { int tab; uint64_t parent; uint64_t profile; int before; };
}
uint64_t ProfileKey(Profile* profile) { return reinterpret_cast<uint64_t>(profile); }
struct Bound { int before_tab; };
struct Host { uint64_t ParentOf(BrowserWindowInterface* browser) { return browser->parent; } };
bool (*g_ardia_hidden_from_extensions)(const BrowserWindowInterface*) = nullptr;
std::set<const BrowserWindowInterface*> hidden;

struct Registry {
  Host* host_ = new Host;
  std::map<int, uint64_t> placed_in_;
  std::map<int, Bound> bound_placements_;
  struct Model { std::map<int, content::WebContents*> contents; } model;
  bool Hosts(BrowserWindowInterface*) { return true; }
  std::set<int> Tabs() {
    std::vector<policy::HostedTab> hosted;
    std::map<uint64_t, base::WeakPtr<Profile>> profiles;
    BUILD
    std::set<int> tabs;
    for (const auto& tab : hosted) {
      assert(model.contents.contains(tab.tab));
      tabs.insert(tab.tab);
    }
    assert(tabs.size() == model.contents.size());
    return tabs;
  }
};

int main() {
  Profile me;
  content::WebContents contents[4] = {{1, &me}, {2, &me}, {3, &me}, {4, &me}};
  ::tabs::TabInterface tabs[4] = {{&contents[0]}, {&contents[1]}, {&contents[2]}, {&contents[3]}};
  BrowserWindowInterface windows[3] = {{10, {&tabs[0], &tabs[1]}}, {10, {&tabs[2]}}, {20, {&tabs[3]}}};
  for (auto& window : windows) all.push_back(&window);
  assert(Registry().Tabs() == (std::set<int>{1, 2, 3, 4}));
  g_ardia_hidden_from_extensions = [](const BrowserWindowInterface* browser) { return hidden.contains(browser); };
  for (int chosen = 0; chosen < 8; ++chosen) {
    hidden.clear();
    std::set<int> expected;
    for (int at = 0; at < 3; ++at) {
      if (chosen >> at & 1) hidden.insert(&windows[at]);
      else for (auto* tab : windows[at].tabs) expected.insert(tab->contents->id);
    }
    assert(Registry().Tabs() == expected);
  }
}
"""

HIDES = r"""
#undef NDEBUG
#include <cassert>
#include <cstdint>
#include <map>
#include <set>

struct Browser {};
using BrowserWindowInterface = Browser;
struct Window {};
using HWND = Window*;
namespace linux_app { bool IsHiddenParent(uint64_t handle) { return handle >= 100; } }

struct Host {
  struct Hosted { PARENT parent; };
  std::map<const Browser*, Hosted> hosted_;
  std::set<PARENT> internal_parents_;
  std::set<PARENT> automation_parents_;
  bool creating_own_page_ = false;
  PARENT ParentOfBrowser(const Browser* browser) const {
    auto found = hosted_.find(browser);
    return found == hosted_.end() ? PARENT() : found->second.parent;
  }
  bool IsOwnPageParent(PARENT parent) const;
  bool HidesFromExtensions(const BrowserWindowInterface* browser) const;
};

FUNCTIONS

int main() {
  HANDLES
  Browser page, stranger;
  for (int state = 0; state < 32; ++state) {
    const bool own = state & 1, automation = state & 2, creating = state & 4, hosted = state & 8, moved = state & 16;
    Host host;
    PARENT parent = own ? hidden : app;
    if (own) host.internal_parents_.insert(hidden);
    if (automation) host.automation_parents_.insert(parent);
    if (hosted) host.hosted_[&page] = {moved ? app : parent};
    host.creating_own_page_ = creating;
    const bool in_own = own && !automation && !moved;
    assert(host.HidesFromExtensions(&page) == (hosted ? in_own : creating));
    assert(host.HidesFromExtensions(&stranger) == creating);
    assert(host.IsOwnPageParent(parent) == (own && !automation));
  }
}
"""


def between(text, start, end):
    at = text.index(start)
    return text[at:text.index(end, at) + len(end)]


def run(program):
    with tempfile.TemporaryDirectory(prefix='ardia-own-pages-') as scratch:
        unit = pathlib.Path(scratch, 'own.cc')
        unit.write_text(program)
        binary = unit.with_suffix('')
        subprocess.run([os.environ.get('CXX', 'c++'), '-std=c++20', '-Wall', '-Wextra', '-Werror', '-Wno-missing-field-initializers',
                        str(unit), '-o', str(binary)], check=True, timeout=120)
        subprocess.run([str(binary)], check=True, timeout=60)


@unittest.skipUnless(shutil.which(os.environ.get('CXX', 'c++')), 'no C++ compiler')
class OwnPagesHiddenFromExtensionsTests(unittest.TestCase):
    def test_extensions_are_told_of_every_tab_but_those_in_hidden_windows(self):
        patch = (REPO / 'engine/patches/chromium-extension-app-windows.patch').read_text()
        added = '\n'.join(line[1:] for line in patch.splitlines() if line.startswith('+'))
        build = added[added.index('  Model Build() {'):]
        run(LISTED.replace('BUILD', between(build, '    GlobalBrowserCollection::GetInstance()->ForEach(', '\n        });')))

    def test_linux_and_windows_hide_their_own_pages_but_not_the_command_lines(self):
        linux, windows = LINUX.read_text(), WINDOWS.read_text()
        inside = [between(linux, f'  bool {name}(', '\n  }\n') for name in ('IsOwnPageParent', 'HidesFromExtensions')]
        run(HIDES.replace('FUNCTIONS', '\n'.join(re.sub(r'^  bool (\w+)\(', r'bool Host::\1(', body) for body in inside))
            .replace('HANDLES', 'const uint64_t app = 1, hidden = 100;').replace('PARENT', 'uint64_t'))
        outside = [between(windows, f'bool Host::{name}(', '\n}\n') for name in ('IsOwnPageParent', 'HidesFromExtensions')]
        run(HIDES.replace('FUNCTIONS', '\n'.join(outside)).replace('HANDLES', 'Window one, two; const HWND app = &one, hidden = &two;')
            .replace('PARENT', 'HWND'))

    def test_a_host_that_hides_windows_may_still_open_its_own_page_in_one(self):
        for path, starts in ((LINUX, '  bool StartLibrary('), (WINDOWS, 'void Host::Start() {')):
            host = path.read_text()
            with self.subTest(host=path.name):
                start = host[host.index(starts):]
                self.assertRegex(start, r'g_ardia_hidden_from_extensions = \[\]\(const BrowserWindowInterface\* browser\) \{\s*return \S+HidesFromExtensions\(browser\);')
                self.assertRegex(start, r'g_ardia_allows_hidden_navigate = \[\]\(const BrowserWindowInterface\*\) \{\s*return \S+core_\.creating_tab\(\);')
                self.assertEqual(host.count('g_ardia_hidden_from_extensions = nullptr;'), host.count('g_ardia_allows_hidden_navigate = nullptr;'))
                self.assertGreater(host.count('g_ardia_hidden_from_extensions = nullptr;'), 0)
                made = between(host, 'base::AutoReset<bool> creating(&creating_own_page_, IsOwnPageParent(parent));', 'CreateHostedBrowser(')
                self.assertNotIn('}', made)
        core = (REPO / 'engine/ardiacore-desktop/src/ardia/desktop/ac_desktop_host_core.cc').read_text()
        opened = core[core.index('content::WebContents* DesktopHostCore::OpenNewTab('):]
        self.assertLess(opened.index('creating(&creating_tab_, true);'), opened.index('Navigate(&params);'))


if __name__ == '__main__':
    unittest.main()
