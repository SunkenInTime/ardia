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
LAYOUTS = ['one', 'same-names', 'form-and-field', 'locked-and-off', 'late-elements']


class RestoredFormStateTests(unittest.TestCase):
    def walk(self, patched):
        with tempfile.TemporaryDirectory(prefix='ardia-restored-form-state-') as directory:
            root = Path(directory)
            shutil.copytree(FIXTURE, root, dirs_exist_ok=True)
            if patched:
                applied = subprocess.run(['git', 'apply', '--whitespace=nowarn', f'--include={FORMS}/form_controller.*',
                                          str(PATCH)], cwd=root,
                                         capture_output=True, text=True, timeout=30)
                self.assertEqual(applied.returncode, 0, applied.stderr)
            for source in ('form_controller.cc', 'form_controller.h'):
                for name in re.findall(r'^#include "([^"]+)"', (root / FORMS / source).read_text(), re.M):
                    header = root / name
                    if not header.exists():
                        header.parent.mkdir(parents=True, exist_ok=True)
                        header.write_text('#include "stand_ins.h"\n')
            built = subprocess.run([COMPILER, '-std=c++20', '-O1', *(['-DPATCHED'] if patched else []), '-I', str(root), '-o', str(root / 'walk'),
                                    str(root / 'driver.cc'), str(root / FORMS / 'form_controller.cc')],
                                   capture_output=True, text=True, timeout=300)
            self.assertEqual(built.returncode, 0, built.stderr[:4000])
            ran = subprocess.run([str(root / 'walk')], capture_output=True, text=True, timeout=300)
            self.assertEqual(ran.returncode, 0, ran.stderr)
        return ran.stdout

    @unittest.skipUnless(COMPILER and shutil.which('git'), 'requires a C++ compiler and git')
    def test_a_tab_closed_at_any_moment_reopens_with_what_its_fields_last_held(self):
        output = self.walk(patched=True)
        results = {name: tuple(map(int, counts)) for name, *counts
                   in re.findall(r'^(\S+) states=(\d+) wrong=(\d+) late=(\d+)$', output, re.M)}
        self.assertEqual(list(results), LAYOUTS, output)
        for name, (states, wrong, late) in results.items():
            with self.subTest(layout=name):
                self.assertGreater(states, 10)
                self.assertEqual(wrong, 0, output)
                self.assertEqual(late, 0, output)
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

    def test_every_change_of_a_field_or_a_checkbox_reaches_the_controller(self):
        patch = PATCH.read_text()
        for source, before, after in (
            ('listed_element.cc', '    return;', '  doc.GetFrame()->Client()->DidUpdateCurrentHistoryItem();'),
            ('html_input_element.cc', '  is_checked_ = now_checked;', ''),
        ):
            with self.subTest(source=source):
                hunk = patch.split(f'+++ b/{FORMS}/{source}\n')[1].split('--- a/')[0]
                self.assertRegex(hunk, re.escape(f' {before}\n') + r'\+  \S*EnsureFormController\(\)\.ControlChanged\(\);\n'
                                 + re.escape(f' {after}\n'))

    def test_every_platform_applies_the_patch(self):
        steps = [line.split() for line in SERIES.read_text().splitlines() if NAME in line]
        self.assertEqual(steps, [['chromium', NAME]])


if __name__ == '__main__':
    unittest.main()
