import os
import pathlib
import re
import shutil
import subprocess
import tempfile
import unittest

from test_shared_ops import DESKTOP, ROOT, SOURCE, STUB_HEADERS, _sanitizer_flags

FIXTURES = ROOT / 'tests/fixtures'
LINUX = ROOT.parent / 'ardiacore-linux/src/ardia/linux'
WINDOWS = ROOT.parents[1] / 'scripts/windows/engine/src/ardia/win'
UNLOADING = DESKTOP / 'ac_desktop_profile_unloading.cc'


def function_body(name, signature):
    source = (DESKTOP / name).read_text()
    body = source[source.index(signature):]
    return body[:body.index('\n}\n') + 3]


@unittest.skipUnless(shutil.which(os.environ.get('CXX', 'c++')), 'no C++ compiler')
class ProfileUnloadingTests(unittest.TestCase):
    def test_idle_profiles_unload_and_a_wake_wins(self):
        compiler = os.environ.get('CXX', 'c++')
        with tempfile.TemporaryDirectory(prefix='ardia-profile-unloading-') as scratch:
            stubs = pathlib.Path(scratch, 'stubs')
            included = re.findall(r'#include "([^"]+)"', UNLOADING.read_text())
            for name in {*included, *(name for name in STUB_HEADERS if name.startswith('base/'))}:
                if name == 'ardia/desktop/ac_desktop_profile_unloading.h':
                    continue
                path = stubs / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(STUB_HEADERS[name] if name.startswith('base/') and name in STUB_HEADERS
                    else '#include "profile_unloading_world.h"\n')
            extracted = pathlib.Path(scratch, 'extracted.cc')
            extracted.write_text('\n'.join([
                '#include "ardia/desktop/ac_desktop_profile_unloading.h"',
                '#include "profile_unloading_world.h"',
                'namespace ardia::desktop {',
                function_body('ac_desktop_profile_ops.cc', 'void ResolveDesktopProfile(').replace(
                    'auto finish = ', 'DesktopProfileCallback finish = '),
                function_body('ac_desktop_profile_ops.cc', 'void FinishDesktopProfileLoad('),
                function_body('ac_desktop_host_core.cc', 'bool DesktopHostCore::UnloadTabKeepingHistory('),
                function_body('ac_desktop_host_core.cc', 'void DesktopHostCore::HandleTabRemoved('),
                '}', '']))
            binary = pathlib.Path(scratch, 'profile_unloading_test')
            built = subprocess.run(
                [compiler, '-std=c++20', *_sanitizer_flags(compiler, scratch), '-Wall', '-Wextra', '-Werror',
                 '-Wno-unused-parameter', '-I', str(stubs), '-I', str(SOURCE), '-I', str(FIXTURES),
                 str(UNLOADING), str(extracted), str(FIXTURES / 'profile_unloading_test.cc'), '-o', str(binary)],
                capture_output=True, text=True, timeout=180)
            self.assertEqual(built.returncode, 0, built.stderr)
            ran = subprocess.run([str(binary)], capture_output=True, text=True, timeout=60)
            self.assertEqual(ran.returncode, 0, ran.stdout + ran.stderr)
            self.assertIn('profile unloading scenarios passed', ran.stdout)

    def test_the_linux_host_answers_the_idle_ops_and_unloads_only_hidden_tabs(self):
        host = (LINUX / 'ac_linux_app_host.cc').read_text()
        dispatch = host[host.index('  void DispatchProfileOp('):]
        self.assertLess(dispatch.index('DispatchDesktopIdleProfileOp('), dispatch.index('DispatchDesktopProfileOp('))
        self.assertIn('hooks.unload_keeping_history = base::BindRepeating(\n'
                      '        &LinuxAppHost::UnloadTabKeepingHistory,', host)
        self.assertIn('return HostsWithoutShowing(BrowserOf(contents)) &&\n'
                      '           core_.UnloadTabKeepingHistory(contents);', host)
        self.assertIn('return found != hosted_.end() && found->second.shown.empty();', host)

    def test_the_windows_host_finds_profiles_by_their_stored_folder_and_unloads_only_hidden_tabs(self):
        host = (WINDOWS / 'host.cc').read_text()
        profile_ops = (WINDOWS / 'profile_ops.cc').read_text()
        dispatch = profile_ops[profile_ops.index('void RunProfileOp('):]
        self.assertLess(dispatch.index('DispatchDesktopIdleProfileOp('), dispatch.index('DispatchDesktopProfileOp('))
        self.assertIn('RunProfileOp(std::move(args), IdleProfileHooks(), std::move(reply));', host)
        self.assertIn('hooks.profile_directory = ProfileDirectoryMapping();', host)
        self.assertIn('return Host::Get()->UnloadTabKeepingHistory(tab);', (WINDOWS / 'tab_calls.cc').read_text())
        self.assertIn('return HostsWithoutShowing(BrowserOf(contents)) &&\n'
                      '         core_.UnloadTabKeepingHistory(contents);', host)
        self.assertIn('return found != hosted_.end() && found->second.shown.empty();', host)


if __name__ == '__main__':
    unittest.main()
