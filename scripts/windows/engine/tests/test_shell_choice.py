import itertools
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
SHELLS = ['', 'webui', 'rnw', 'WebUI']
TYPES = ['', 'renderer']

FIXTURE = r"""
#include <iostream>
#include <string>
#include <string_view>
struct LaunchSwitches { std::wstring process_type, shell; bool headless; };
LaunchSwitches g_switches;
bool g_app;
LaunchSwitches ParseLaunchSwitches(const std::wstring&) { return g_switches; }
bool ReactNativeAppLibraryBesideExe() { return g_app; }
namespace install_static { using ::ReactNativeAppLibraryBesideExe; }
constexpr char kProcessTypeSwitch[] = "type";
constexpr char kShellSwitch[] = "ardia-shell";
constexpr char kHeadlessSwitch[] = "headless";
namespace base {
struct CommandLine {
  std::wstring GetSwitchValueNative(std::string_view name) const {
    return name == kProcessTypeSwitch ? g_switches.process_type : name == kShellSwitch ? g_switches.shell : std::wstring();
  }
  bool HasSwitch(std::string_view name) const { return name == kHeadlessSwitch && g_switches.headless; }
};
}
constexpr wchar_t kReactNativeShell[] = L"rnw";
constexpr wchar_t kWebUIShell[] = L"webui";
"""

MAIN = r"""
int main() {
  for (const wchar_t* type : {TYPES})
    for (const wchar_t* shell : {SHELLS})
      for (bool headless : {false, true})
        for (bool app : {false, true}) {
          g_switches = {type, shell, headless};
          g_app = app;
          std::cout << IsWebUIShellCommandLine(L"") << WebUIShellRequested(base::CommandLine()) << HostsReactNativeApp(L"") << "\n";
        }
}
"""


def added(patch, signature):
    lines = [line[1:] for line in (ROOT / 'patches' / patch).read_text().splitlines() if line.startswith('+')]
    start = next(at for at, line in enumerate(lines) if line.startswith(signature))
    return '\n'.join(lines[start:lines.index('}', start) + 1])


def wide(values):
    return ', '.join(f'L"{value}"' for value in values)


@unittest.skipUnless(shutil.which('c++'), 'needs a C++ compiler')
class ShellChoice(unittest.TestCase):
    def test_an_installed_app_opens_whatever_shell_an_old_link_or_shortcut_names(self):
        policy = (ROOT / 'src/ardia/win/webui/webui_policy.h').read_text()
        selected = re.search(r'inline constexpr bool WebUIShellSelected\(.*?\n}\n', policy, re.S).group(0)
        mode = (ROOT / 'src/ardia/win/webui/webui_mode.cc').read_text()
        requested = re.search(r'bool WebUIShellRequested\(.*?\n}\n', mode, re.S).group(0)
        source = '\n'.join([
            FIXTURE, selected, requested,
            added('chromium-win-webui-user-data-dir.patch', 'bool IsWebUIShellCommandLine('),
            added('chromium-win-data-dir-picks-profile.patch', 'bool HostsReactNativeApp('),
            MAIN.replace('TYPES', wide(TYPES)).replace('SHELLS', wide(SHELLS)),
        ])
        with tempfile.TemporaryDirectory() as folder:
            main = Path(folder) / 'main.cc'
            main.write_text(source)
            subprocess.run(['c++', '-std=c++20', str(main), '-o', f'{folder}/main'], check=True)
            answers = subprocess.run([f'{folder}/main'], check=True, capture_output=True, text=True).stdout.split()
        cases = list(itertools.product(TYPES, SHELLS, [False, True], [False, True]))
        self.assertEqual(len(answers), len(cases))
        for (kind, shell, headless, app), answer in zip(cases, answers):
            with self.subTest(type=kind, shell=shell, headless=headless, app=app):
                early, late, hosts = (bit == '1' for bit in answer)
                self.assertEqual(early, late, 'the engine refuses to start when its two decisions differ')
                self.assertEqual(hosts, not kind and not headless and app)
                if app:
                    self.assertFalse(early, 'the retired shell has no files beside the app')
                elif not kind and shell == 'webui':
                    self.assertTrue(early)


if __name__ == '__main__':
    unittest.main()
