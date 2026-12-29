import importlib.util
import os
from pathlib import Path
import re
import subprocess
import tempfile
import unittest
from support import ROOT, REPO, SOURCE, LINUX, DESKTOP_SOURCE


class DesktopCoreTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.directory = tempfile.TemporaryDirectory(prefix='ardia-desktop-core-')
        cls.binary = Path(cls.directory.name) / 'desktop-core'
        subprocess.run([os.environ.get('CXX', 'c++'), '-std=c++20', '-Wall', '-Wextra', '-Werror', '-g',
                        '-fsanitize=address,undefined', '-fno-omit-frame-pointer', '-I', str(SOURCE), '-I', str(DESKTOP_SOURCE),
                        str(ROOT / 'tests/desktop_core_test.cc'), '-o', str(cls.binary)],
                       check=True, text=True, timeout=180)

    @classmethod
    def tearDownClass(cls):
        cls.directory.cleanup()

    def run_case(self, scenario):
        with tempfile.TemporaryDirectory(prefix=f'ardia-desktop-{scenario}-') as root:
            result = subprocess.run([str(self.binary), scenario, os.path.realpath(root)], text=True, timeout=60,
                                    capture_output=True, env={**os.environ, 'UBSAN_OPTIONS': 'halt_on_error=1'})
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertEqual(result.stdout, 'ok\n')

    def test_desktop_entries_parse_strictly_and_exec_quoting_round_trips(self):
        self.run_case('entries')

    def test_tools_come_from_absolute_path_folders_and_an_entry_must_start_this_copy(self):
        self.run_case('tools')

    def test_launch_at_login_writes_reads_and_removes_the_autostart_entry_without_following_links(self):
        self.run_case('login')

    def test_external_links_refuse_schemes_that_run_or_read_local_content(self):
        self.run_case('schemes')

    def test_the_host_advertises_and_routes_the_system_calls(self):
        host = (LINUX / 'ac_linux_host.cc').read_text()
        self.assertIn('for (const char* capability : ardia::linux_desktop::kSystemCapabilities) capabilities.Append(capability);', host)
        self.assertIn('if (ardiacore::LinuxSystemInvokes(method)) {\n    return ardiacore::LinuxSystemInvoke(method, values, std::move(done));', host)
        core = (LINUX / 'ac_linux_desktop_core.h').read_text()
        for name in ('ArdiaSystem.launchAtLoginStatus', 'ArdiaSystem.setLaunchAtLogin', 'ArdiaApp.openExternalURL'):
            self.assertIn(f'"{name}"', core)
        build = (LINUX / 'BUILD.gn').read_text()
        for name in ('ac_linux_desktop_core.cc', 'ac_linux_desktop_core.h', 'ac_linux_system.cc', 'ac_linux_system.h'):
            self.assertIn(f'"{name}"', build)

    def test_background_instances_never_run_a_tool_write_the_entry_or_open_an_app(self):
        glue = (LINUX / 'ac_linux_system.cc').read_text()
        invoke = glue[glue.index('void LinuxSystemInvoke('):]
        login = invoke[invoke.index('"ArdiaSystem.setLaunchAtLogin"'):]
        self.assertLess(login.index('BackgroundInstance()'), login.index('Worker()'))
        external = glue[glue.index('void OpenExternalUrl('):glue.index('bool LinuxSystemInvokes(')]
        self.assertLess(external.index('ExternalSchemeAllowed'), external.index('BackgroundInstance()'))
        self.assertLess(external.index('BackgroundInstance()'), external.index('platform_util::OpenExternal(url)'))
        self.assertEqual(glue.count('platform_util::OpenExternal'), 1)
        self.assertNotIn('getenv', glue)
        self.assertNotIn('base/environment.h', glue)
        self.assertNotIn('getenv', (LINUX / 'ac_linux_desktop_core.cc').read_text())

    def test_only_the_app_reads_or_changes_the_default_browser_on_linux(self):
        sources = {str(path.relative_to(SOURCE)): path.read_text() for path in SOURCE.rglob('*') if path.suffix in ('.cc', '.h')}
        self.assertTrue({'ardia/core/ac_launch_switches_linux.cc', 'ardia/linux/ac_linux_system.cc'} <= set(sources))
        for word in ('xdg-settings', 'default-web-browser', 'isDefaultBrowser', 'setAsDefaultBrowser'):
            self.assertEqual([name for name, text in sources.items() if word in text], [], word)
        self.assertIn('xdg-settings', (REPO / 'crates/app/src/system_setup/linux.rs').read_text())

    def test_the_packaged_desktop_entry_is_the_one_the_engine_looks_for(self):
        desktop_id = re.search(r'kDesktopId\[\] = "([^"]+)"', (LINUX / 'ac_linux_desktop_core.h').read_text()).group(1)
        spec = importlib.util.spec_from_file_location('linux_formats', REPO / 'scripts/build/linux/linux_formats.py')
        formats = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(formats)
        entries = formats.desktop_entries()
        self.assertIn(desktop_id, entries)
        main = entries[desktop_id]
        for needed in ('Type=Application', 'Exec=ardia %U', 'x-scheme-handler/http;', 'x-scheme-handler/https;'):
            self.assertIn(needed, main)
        self.assertNotIn('NoDisplay=true', main)
        package = (REPO / 'scripts/build/linux/package.py').read_text()
        self.assertIn("root / 'share/applications'", package)
        self.assertIn('linux_formats.desktop_entries().items()', package)
        install = (REPO / 'scripts/build/linux/install.sh').read_text()
        self.assertIn('"$source_root"/share/applications/ardia*.desktop', install)
        self.assertIn('s|^Exec=ardia |Exec=$prefix/bin/ardia |', install)
        self.assertIn('"$target/share/applications/${entry##*/}"', install)

if __name__ == '__main__':
    unittest.main()
