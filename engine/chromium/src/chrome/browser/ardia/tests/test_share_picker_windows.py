#!/usr/bin/env python3
import os
import pathlib
import re
import shutil
import subprocess
import tempfile
import unittest

REPO = pathlib.Path(__file__).resolve().parents[7]
PATCH = 'chromium-share-picker-skips-hidden-windows.patch'
HOOK = 'g_ardia_hidden_from_sharing'
LINUX = REPO / 'engine/ardiacore-linux/src/ardia/linux'
WINDOWS = REPO / 'scripts/windows/engine/src/ardia/win'

PROGRAM = r"""
#undef NDEBUG
#include <cassert>
#include <functional>
#include <map>
#include <set>
#include <string>
#include <vector>

struct BrowserWindowInterface {
  std::string profile;
};

HOOK_DEFINITION

using Browsers = std::vector<BrowserWindowInterface*>;

Browsers Listed(const Browsers& all, const std::string& profile) {
  Browsers browsers;
  const auto visit = [&browsers, &profile](BrowserWindowInterface* browser) {
    SKIP
    if (browser->profile == profile) browsers.push_back(browser);
    return true;
  };
  for (BrowserWindowInterface* browser : all) {
    if (!visit(browser)) break;
  }
  return browsers;
}

std::set<const BrowserWindowInterface*> hidden;

int main() {
  BrowserWindowInterface windows[4] = {{"me"}, {"me"}, {"me"}, {"other"}};
  Browsers all;
  for (auto& window : windows) all.push_back(&window);
  assert(Listed(all, "me") == (Browsers{&windows[0], &windows[1], &windows[2]}));
  g_ardia_hidden_from_sharing = [](const BrowserWindowInterface* browser) { return hidden.contains(browser); };
  for (int chosen = 0; chosen < 16; ++chosen) {
    hidden.clear();
    Browsers expected;
    for (int at = 0; at < 4; ++at) {
      if (chosen >> at & 1) hidden.insert(&windows[at]);
      else if (at < 3) expected.push_back(&windows[at]);
    }
    assert(Listed(all, "me") == expected);
  }
}
"""

PARENTS = r"""
#undef NDEBUG
#include <cassert>
#include <map>
#include <set>
#include <string>

struct Window {};
using HWND = Window*;
struct Browser {};
using BrowserWindowInterface = Browser;
struct Args {
  bool on;
  struct Answer {
    bool on;
    bool value_or(bool) const { return on; }
  };
  Answer FindBool(const char*) const { return {on}; }
};

struct Host {
  struct Hosted { HWND parent = nullptr; };
  std::map<Browser*, Hosted> hosted_;
  std::set<HWND> internal_parents_;
  static Host* Get() { static Host host; return &host; }
  void Mark(HWND window, Args args) {
    MARK
  }
  void Detach(HWND window) {
    DETACH
    for (auto& entry : hosted_) {
      if (entry.second.parent == window) entry.second.parent = nullptr;
    }
  }
};

int main() {
  bool (*hidden)(const BrowserWindowInterface*) = HIDDEN;
  Host* host = Host::Get();
  Window app, blocker;
  Browser page, blank, stranger;
  host->hosted_[&page].parent = &app;
  host->hosted_[&blank].parent = &blocker;
  assert(!hidden(&page) && !hidden(&blank));
  host->Mark(&blocker, {true});
  assert(!hidden(&page) && hidden(&blank) && !hidden(&stranger) && !hidden(nullptr));
  host->hosted_[&blank].parent = &app;
  assert(!hidden(&blank));
  host->hosted_[&blank].parent = &blocker;
  host->Mark(&blocker, {false});
  assert(!hidden(&blank));
  host->Mark(&blocker, {true});
  host->Detach(&blocker);
  assert(!hidden(&blank));
  host->hosted_[&blank].parent = &blocker;
  assert(!hidden(&blank));
}
"""


def between(text, start, end):
    at = text.index(start) + len(start)
    return text[at:text.index(end, at)]


def run(program):
    with tempfile.TemporaryDirectory(prefix='ardia-share-picker-') as scratch:
        unit = pathlib.Path(scratch, 'share.cc')
        unit.write_text(program)
        binary = unit.with_suffix('')
        subprocess.run([os.environ.get('CXX', 'c++'), '-std=c++20', '-Wall', '-Wextra', '-Werror', str(unit), '-o', str(binary)], check=True, timeout=120)
        subprocess.run([str(binary)], check=True, timeout=60)


class SharePickerWindowTests(unittest.TestCase):
    def setUp(self):
        self.patch = (REPO / 'engine/patches' / PATCH).read_text()
        self.linux = (LINUX / 'ac_linux_app_host.cc').read_text()
        self.windows = (WINDOWS / 'host.cc').read_text()

    @unittest.skipUnless(shutil.which(os.environ.get('CXX', 'c++')), 'no C++ compiler')
    def test_the_picker_leaves_out_hidden_windows_and_keeps_the_rest_in_order(self):
        added = '\n'.join(line[1:] for line in self.patch.splitlines() if line.startswith('+') and not line.startswith('+++'))
        definition = re.search(rf'bool \(\*{HOOK}\)\(.*?;', added, re.S).group(0)
        skip = added[added.index(f'        if ({HOOK} &&'):]
        run(PROGRAM.replace('HOOK_DEFINITION', definition).replace('SKIP', skip))

    @unittest.skipUnless(shutil.which(os.environ.get('CXX', 'c++')), 'no C++ compiler')
    def test_windows_hides_exactly_the_windows_the_app_calls_internal(self):
        op = between(self.windows, '  if (op == "setInternal") {\n', '  if (op == "setAutomation") {')
        mark = op[op.index('    if (args.FindBool("on")'):op.index('    std::move(reply).Run(base::Value(Ok()));')]
        detach = re.search(r'^  internal_parents_\.erase\(window\);$', between(self.windows, 'void Host::DetachWindow(HWND window) {', '\n}\n'), re.M).group(0)
        hidden = between(self.windows, f'  {HOOK} = ', '  };\n') + '  }'
        run(PARENTS.replace('MARK', mark).replace('DETACH', detach).replace('HIDDEN', hidden))
        self.assertIn('  internal_parents_.clear();', between(self.windows, 'void Host::Stop() {', '\n}\n'))

    def test_linux_hides_the_pages_of_its_hidden_parents(self):
        start = between(self.linux, 'bool StartLibrary(', 'void StopLibrary(')
        self.assertIn(f'''    {HOOK} = [](const BrowserWindowInterface* browser) {{
      return linux_app::IsHiddenParent(TheHost().ParentOfBrowser(browser));
    }};''', start)

    def test_the_mac_hides_the_same_windows_as_from_extensions(self):
        seams = (REPO / 'engine/ardiacore/src/ardia/core/ac_seams.mm').read_text()
        self.assertIn(f'{HOOK} = &IsHiddenFromExtensions;', seams)

    def test_every_system_builds_the_patch(self):
        self.assertIn(f'chromium {PATCH}', (REPO / 'engine/patches/series').read_text().splitlines())


if __name__ == '__main__':
    unittest.main()
