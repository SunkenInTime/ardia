import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
CORE = REPO / 'engine/ardiacore/src/ardia/core'
PATCH = REPO / 'engine/patches/chromium-desktop-app-move-no-new-tab.patch'
CHECK = 'NeedsTabToStayOpen'

STUBS = r'''
#include <cstdio>
#include <initializer_list>
#define BUILDFLAG(name) BUILDFLAG_##name
struct TabStripModel { int tabs; int count() const { return tabs; } };
struct BrowserWindowInterface {
  enum Type { TYPE_NORMAL, TYPE_POPUP, TYPE_APP, TYPE_DEVTOOLS };
  Type type;
  TabStripModel model;
  Type GetType() const { return type; }
  TabStripModel* GetTabStripModel() { return &model; }
};
bool g_ardia_linux_hosts_normal_windows = false;
bool g_ardia_win_hosts_normal_windows = false;
#if BUILDFLAG(IS_MAC)
extern bool (*g_ardia_outlives_its_tabs)(const BrowserWindowInterface* browser);
#endif
'''

MAIN = r'''
int main() {
  for (int hosted : {0, 1, 2}) {
    g_ardia_linux_hosts_normal_windows = g_ardia_win_hosts_normal_windows = hosted == 1;
#if BUILDFLAG(IS_MAC)
    if (hosted == 1) g_ardia_outlives_its_tabs = [](const BrowserWindowInterface*) { return true; };
    if (hosted == 2) g_ardia_outlives_its_tabs = [](const BrowserWindowInterface*) { return false; };
#endif
    for (int type = 0; type < 4; ++type)
      for (int tabs = 1; tabs < 4; ++tabs) {
        BrowserWindowInterface browser{static_cast<BrowserWindowInterface::Type>(type), {tabs}};
        std::printf("%d %d %d %d\n", hosted, type, tabs, NeedsTabToStayOpen(&browser));
      }
  }
}
'''


def added():
    lines = PATCH.read_text().splitlines()
    return '\n'.join(line[1:] for line in lines if line.startswith('+') and not line.startswith('+++'))


class TestAPageThatMovesToItsAppLeavesNoNewTab(unittest.TestCase):
    def test_both_places_that_open_a_new_tab_ask_first(self):
        removed = [line for line in PATCH.read_text().splitlines() if re.match(r'-(?!-- )', line)]
        self.assertEqual(removed, ['-  if (source_browser->GetTabStripModel()->count() == 1) {',
                                   '-  if (foreground_browser->GetTabStripModel()->count() == 1) {'])
        self.assertEqual(re.findall(rf'if \({CHECK}\((\w+)\)\)', added()), ['source_browser', 'foreground_browser'])

    def test_only_a_page_window_ardia_hosts_goes_without_one(self):
        compiler = shutil.which('clang++') or shutil.which('g++')
        self.assertIsNotNone(compiler, 'needs a C++ compiler')
        code = added().replace('#include "ardia/core/ac_hooks.h"  // nogncheck\n', '')
        flags = code[code.index('#if'):code.index('#endif') + len('#endif')]
        check = code[code.index(f'bool {CHECK}'):code.index('\n}\n', code.index(f'bool {CHECK}')) + 3]
        for system in ('LINUX', 'WIN', 'MAC'):
            with self.subTest(system=system), tempfile.TemporaryDirectory(prefix='ardia-app-move-') as folder:
                defines = [f'-DBUILDFLAG_IS_{name}={int(name == system)}' for name in ('LINUX', 'WIN', 'MAC')]
                source = Path(folder, 'move.cc')
                source.write_text('\n'.join((STUBS, flags, check, MAIN)))
                subprocess.run([compiler, '-std=c++20', '-Wall', '-Werror', *defines, str(source), '-o', f'{folder}/move'],
                               check=True, timeout=60)
                rows = subprocess.run([f'{folder}/move'], check=True, capture_output=True, text=True, timeout=30).stdout
                self.assertEqual(len(rows.splitlines()), 36)
                for hosted, kind, tabs, opens in (map(int, row.split()) for row in rows.splitlines()):
                    ardias_page = hosted == 1 and kind == 0
                    self.assertEqual(bool(opens), tabs == 1 and not ardias_page, (hosted, kind, tabs))

    def test_the_mac_says_which_windows_stay(self):
        seams = (CORE / 'ac_seams.mm').read_text()
        self.assertIn('g_ardia_outlives_its_tabs = &OutlivesItsTabs;', seams[seams.index('void InstallChromeHooks()'):])
        body = re.search(r'bool OutlivesItsTabs\(const BrowserWindowInterface\* browser\) \{\n(.*?)\n\}', seams, re.S)[1]
        self.assertEqual(body.split(), 'WindowHost* host = WindowHost::ForBrowser(browser); return host && !host->closing();'.split())
        series = (PATCH.parent / 'series').read_text().splitlines()
        self.assertIn(f'chromium {PATCH.name}', series)


if __name__ == '__main__':
    unittest.main()
