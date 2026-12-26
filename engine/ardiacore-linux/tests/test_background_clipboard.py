import pathlib
import shutil
import subprocess
import tempfile
import unittest
from support import LINUX, ROOT

PATCHES = ROOT.parent / 'patches'
NAME = 'chromium-linux-background-clipboard.patch'

HARNESS = r'''#include <cstdio>
#include <string>
#include <string_view>

static std::string g_switch;
static bool g_platform_clipboard = true;

namespace base {
struct CommandLine {
  static CommandLine* ForCurrentProcess() { static CommandLine line; return &line; }
  bool HasSwitch(std::string_view name) const { return name == g_switch; }
};
}

namespace ui {
struct Clipboard {
  static Clipboard* Create();
  virtual const char* Name() const = 0;
  virtual ~Clipboard() = default;
};
struct ClipboardOzone : Clipboard { const char* Name() const override { return "system"; } };
struct ClipboardNonBacked : Clipboard { const char* Name() const override { return "private"; } };
struct OzonePlatform {
  static OzonePlatform* GetInstance() { static OzonePlatform platform; return &platform; }
  void* GetPlatformClipboard() { return g_platform_clipboard ? this : nullptr; }
};

Clipboard* Clipboard::Create() {
@PATCHED@
}
}

int main() {
  for (const char* name : {"", "ardia-private-clipboard", "ardia-background", "background"}) {
    for (bool platform : {true, false}) {
      g_switch = name;
      g_platform_clipboard = platform;
      ui::Clipboard* clipboard = ui::Clipboard::Create();
      std::printf("%s/%d=%s\n", name, platform, clipboard->Name());
      delete clipboard;
    }
  }
}
'''


def desktop_branch(text):
    after = '\n'.join(line[1:] for line in text.split('\n@@ ', 1)[1].split('\n')[1:] if line[:1] in ('+', ' '))
    return after.split('#else\n', 1)[1] + '\n  }\n  return new ClipboardNonBacked;'


class BackgroundClipboardTest(unittest.TestCase):
    def created(self, branch):
        compiler = shutil.which('clang++') or shutil.which('g++')
        if not compiler:
            self.skipTest('no C++ compiler')
        with tempfile.TemporaryDirectory() as folder:
            source = pathlib.Path(folder) / 'factory.cc'
            source.write_text(HARNESS.replace('@PATCHED@', branch))
            program = pathlib.Path(folder) / 'factory'
            subprocess.run([compiler, '-std=c++20', '-o', str(program), str(source)], check=True)
            ran = subprocess.run([str(program)], capture_output=True, text=True, timeout=60, check=True)
            return dict(line.split('=') for line in ran.stdout.splitlines())

    def test_only_the_private_clipboard_switch_gets_the_private_clipboard(self):
        self.assertEqual(self.created(desktop_branch((PATCHES / NAME).read_text())), {
            '/1': 'system', '/0': 'private',
            'ardia-private-clipboard/1': 'private', 'ardia-private-clipboard/0': 'private',
            'ardia-background/1': 'system', 'ardia-background/0': 'private',
            'background/1': 'system', 'background/0': 'private',
        })

    def test_the_series_applies_it_on_linux_only(self):
        steps = [line.split() for line in (PATCHES / 'series').read_text().splitlines()]
        self.assertEqual([step for step in steps if NAME in step], [['chromium', NAME, 'linux']])

    def test_the_switch_it_reads_is_the_one_the_launch_sets(self):
        config = (LINUX / 'ac_linux_launch_config.h').read_text()
        self.assertIn('kPrivateClipboardSwitch[] = "ardia-private-clipboard"', config)
        self.assertIn('HasSwitch("ardia-private-clipboard")', (PATCHES / NAME).read_text())

    def test_the_host_offers_a_shared_clipboard_only_when_it_is_private(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        self.assertEqual(host.count('ArdiaShell.privateClipboard'), 1)
        self.assertIn('if (LinuxPrivateClipboard()) {\n      capabilities.Append("ArdiaShell.privateClipboard");', host)


if __name__ == '__main__':
    unittest.main()
