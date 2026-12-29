import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[4]
NAME = 'chromium-restored-form-state-until-restored.patch'
PATCH = REPO / 'engine/patches' / NAME
SERIES = REPO / 'engine/patches/series'
FIXTURE = Path(__file__).resolve().parent / 'fixtures/restored-form-state'
FORMS = Path('third_party/blink/renderer/core/html/forms')
COMPILER = shutil.which('clang++') or shutil.which('g++')
LAYOUTS = ['one', 'same-names', 'form-and-field', 'locked-and-off', 'late-elements', 'boxes']


class RestoredFormStateTests(unittest.TestCase):
    def walk(self, patched):
        with tempfile.TemporaryDirectory(prefix='ardia-restored-form-state-') as directory:
            root = Path(directory)
            shutil.copytree(FIXTURE, root, dirs_exist_ok=True)
            if patched:
                applied = subprocess.run(['git', 'apply', '-C2', '--whitespace=nowarn', str(PATCH)], cwd=root,
                                         capture_output=True, text=True, timeout=30)
                self.assertEqual(applied.returncode, 0, applied.stderr)
            for source in ('form_controller.cc', 'form_controller.h'):
                for name in re.findall(r'^#include "([^"]+)"', (root / FORMS / source).read_text(), re.M):
                    header = root / name
                    if not header.exists():
                        header.parent.mkdir(parents=True, exist_ok=True)
                        header.write_text('#include "stand_ins.h"\n')
            sources = [root / 'driver.cc', *(root / FORMS / name for name in
                                             ('form_controller.cc', 'html_input_element.cc', 'listed_element.cc'))]
            built = subprocess.run([COMPILER, '-std=c++20', '-O1', '-I', str(root), '-o', str(root / 'walk'), *map(str, sources)],
                                   capture_output=True, text=True, timeout=300)
            self.assertEqual(built.returncode, 0, built.stderr[:4000])
            ran = subprocess.run([str(root / 'walk')], capture_output=True, text=True, timeout=300)
            self.assertEqual(ran.returncode, 0, ran.stderr)
        return ran.stdout

    @unittest.skipUnless(COMPILER and shutil.which('git'), 'requires a C++ compiler and git')
    def test_a_tab_closed_at_any_moment_reopens_with_what_its_fields_last_held(self):
        output = self.walk(patched=True)
        results = {name: tuple(map(int, counts)) for name, *counts
                   in re.findall(r'^(\S+) states=(\d+) wrong=(\d+) late=(\d+) extra=(\d+)$', output, re.M)}
        self.assertEqual(list(results), LAYOUTS, output)
        for name, (states, wrong, late, extra) in results.items():
            with self.subTest(layout=name):
                self.assertGreater(states, 10)
                self.assertEqual(wrong, 0, output)
                self.assertEqual(late, 0, output)
                self.assertEqual(extra, 0, output)
        self.assertIn('reports 1 2 3 fresh 0\n', output)
        self.assertIn('error-page 1 1\n', output)
        self.assertIn('detached 0\n', output)
        self.assertIn('renamed [W]\n', output)
        self.assertIn('moved [W]\n', output)
        self.assertIn('replaced [search] front []\n', output)
        self.assertRegex(output, r'named-late( \[typed\] (\d+)) \[typed\] \2 \[typed\] \2\n')
        self.assertIn('removed-field 1 0\n', output)
        self.assertIn('nothing-kept 0\n', output)

    @unittest.skipUnless(COMPILER, 'requires a C++ compiler')
    def test_chromium_alone_loses_the_values_before_the_restore(self):
        output = self.walk(patched=False)
        self.assertNotIn(' wrong=0 ', output)

    @unittest.skipUnless(COMPILER and shutil.which('git'), 'requires a C++ compiler and git')
    def test_a_ticked_box_in_a_page_that_was_not_restored_is_reported(self):
        output = self.walk(patched=True)
        self.assertIn('fresh-choices 1 [on off on]\n', output)
        self.assertIn('many-ticks 1 1\n', output)
        self.assertIn('inactive 0\n', output)

    def test_every_platform_applies_the_patch(self):
        steps = [line.split() for line in SERIES.read_text().splitlines() if NAME in line]
        self.assertEqual(steps, [['chromium', NAME]])


if __name__ == '__main__':
    unittest.main()
