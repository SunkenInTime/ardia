from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

from support import FIXTURES, REPO, ROOT, compile_and_run

PATCHES = REPO / 'engine/patches'
PATCH = 'chromium-linux-wayland-scroll-without-focus.patch'
SOURCE = 'ui/ozone/platform/wayland/host/wayland_event_source.cc'
CHROMIUM = FIXTURES / 'chromium_159_wayland_event_source.txt'


class WaylandScrollTests(unittest.TestCase):
    def test_the_patch_is_for_linux_only(self):
        steps = [line.split() for line in (PATCHES / 'series').read_text().splitlines() if PATCH in line]
        self.assertEqual(steps, [['chromium', PATCH, 'linux']])

    def test_scroll_and_fling_stay_with_the_focused_page_and_current_gesture(self):
        if shutil.which('git') is None:
            self.skipTest('git is unavailable')
        with tempfile.TemporaryDirectory(prefix='ardia-wayland-scroll-') as directory:
            target = Path(directory) / SOURCE
            target.parent.mkdir(parents=True)
            target.write_text(CHROMIUM.read_text())
            applied = subprocess.run(['git', 'apply', '--whitespace=nowarn', str(PATCHES / PATCH)], cwd=directory,
                                     capture_output=True, text=True, timeout=30)
            self.assertEqual(applied.returncode, 0, applied.stderr)
            (Path(directory) / 'wayland_event_source_patched.inc').write_text(target.read_text())
            output = compile_and_run(self, 'wayland-scroll', [ROOT / 'tests/wayland_scroll_test.cc'], extra_includes=[directory])
        self.assertEqual(output, 'ok\n')


if __name__ == '__main__':
    unittest.main()
