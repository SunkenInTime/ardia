import os
import pathlib
import re
import shutil
import subprocess
import tempfile
import unittest

TESTS = pathlib.Path(__file__).resolve().parent
SOURCE = TESTS.parent / 'src'
CHANNEL = SOURCE / 'ardia/desktop/ac_desktop_page_channel.cc'
REPO = TESTS.parents[2]
LINUX = REPO / 'engine/ardiacore-linux/src/ardia/linux'
WIN = REPO / 'scripts/windows/engine/src/ardia/win'


class PageHostBinderTests(unittest.TestCase):
    def test_the_binder_each_os_installs_registers_the_shared_channel_itself(self):
        for path, name, installer, install in (
                (LINUX / 'ac_linux_page_channel.cc', 'RegisterLinuxPageHostBinder', LINUX / 'ac_linux_host.cc',
                 'g_ardia_linux_page_host_binder = &ardiacore::RegisterLinuxPageHostBinder;'),
                (WIN / 'page_links_session.cc', 'PageLinks::RegisterHostBinder', WIN / 'main.cc',
                 'g_ardia_linux_page_host_binder = &PageLinks::RegisterHostBinder;')):
            with self.subTest(os=path.name):
                text = path.read_text()
                body = text[text.index(f'void {name}('):]
                self.assertIn('DesktopPageChannel::RegisterBinder(frame, registry);', body[:body.index('\n}\n')])
                self.assertEqual(re.findall(r'g_ardia_linux_page_host_binder = [^;]*;', installer.read_text()), [install])

    def test_the_shared_layer_never_replaces_the_binder(self):
        for path in SOURCE.rglob('*.cc'):
            with self.subTest(path=path.name):
                self.assertNotIn('g_ardia_linux_page_host_binder', path.read_text())


@unittest.skipUnless(shutil.which(os.environ.get('CXX', 'c++')), 'no C++ compiler')
class PageChannelTests(unittest.TestCase):
    def build(self, channel_text):
        with tempfile.TemporaryDirectory(prefix='ardia-page-channel-') as scratch:
            root = pathlib.Path(scratch)
            channel = root / 'channel.cc'
            channel.write_text(channel_text)
            for text in (channel_text, CHANNEL.with_suffix('.h').read_text()):
                for include in re.findall(r'#include "([^"]+)"', text):
                    if include.startswith('ardia/desktop/ac_desktop_page_'):
                        continue
                    stub = root / 'stubs' / include
                    stub.parent.mkdir(parents=True, exist_ok=True)
                    stub.write_text(f'#include "{TESTS / "page_channel_stubs.h"}"\n')
            binary = root / 'page_channel_test'
            subprocess.run([os.environ.get('CXX', 'c++'), '-std=c++20', '-O1', '-Wall', '-Wextra', '-Werror',
                            '-Wno-unused-parameter', '-fsanitize=address,undefined', '-I', str(root / 'stubs'),
                            '-I', str(SOURCE), str(channel), str(TESTS / 'page_channel_test.cc'), '-o', str(binary)],
                           check=True, timeout=120)
            return subprocess.run([str(binary)], capture_output=True, text=True, timeout=60)

    def test_the_channel_holds_its_boundary_in_every_reachable_state(self):
        result = self.build(CHANNEL.read_text())
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('lifecycle:', result.stdout)
        print(result.stdout.strip())


if __name__ == '__main__':
    unittest.main()
