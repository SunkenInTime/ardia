import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest

TESTS = Path(__file__).resolve().parent
ARDIACORE = TESTS.parent
CORE = ARDIACORE / 'src/ardia/core'
APPLY = ARDIACORE / 'apply.sh'


def extract_hook(script: str, target_suffix: str) -> tuple[str, str]:
    hooklib = re.search(r"read -r -d '' hooklib <<'PY' \|\| true\n(.*?)\nPY", script, re.S).group(1)
    pattern = (
        r'hook "\$src/' + re.escape(target_suffix) + r'" "[^"]+" <<\'PY\'\n(.*?)\nPY'
    )
    body = re.search(pattern, script, re.S).group(1)
    return hooklib, body


class AutoPipHiddenTests(unittest.TestCase):
    def test_auto_pip_hook_blocks_entry_only_while_app_is_hidden(self):
        script = APPLY.read_text()
        hooklib, body = extract_hook(
            script, 'chrome/browser/picture_in_picture/auto_picture_in_picture_tab_helper.cc'
        )
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            header = root / 'ardia/core/ac_hooks.h'
            header.parent.mkdir(parents=True)
            header.write_text('extern bool (*g_ardia_app_hidden)();\n')

            source = root / 'auto_picture_in_picture_tab_helper.cc'
            source.write_text(
                '#include <cstdio>\n'
                'struct AutoPictureInPictureTabHelper {\n'
                '  int entered = 0;\n'
                '  void MaybeEnterAutoPictureInPicture();\n'
                '};\n'
                'void AutoPictureInPictureTabHelper::MaybeEnterAutoPictureInPicture() {\n'
                '  entered++;\n'
                '}\n'
                'static bool g_hidden = false;\n'
                'static bool IsHidden() { return g_hidden; }\n'
                'int main() {\n'
                '  AutoPictureInPictureTabHelper helper;\n'
                '  helper.MaybeEnterAutoPictureInPicture();\n'
                '  if (helper.entered != 1) return 1;\n'
                '  g_ardia_app_hidden = &IsHidden;\n'
                '  g_hidden = false;\n'
                '  helper.MaybeEnterAutoPictureInPicture();\n'
                '  if (helper.entered != 2) return 2;\n'
                '  g_hidden = true;\n'
                '  helper.MaybeEnterAutoPictureInPicture();\n'
                '  if (helper.entered != 2) return 3;\n'
                '  g_hidden = false;\n'
                '  helper.MaybeEnterAutoPictureInPicture();\n'
                '  if (helper.entered != 3) return 4;\n'
                '  return 0;\n'
                '}\n'
            )

            runner = hooklib + '\n' + body
            for mode in ('apply', 'check'):
                subprocess.run(
                    [sys.executable, '-c', runner, mode, str(source), 'auto pip hidden'],
                    check=True,
                )

            binary = root / 'auto-pip-hidden'
            subprocess.run(
                [
                    os.environ.get('CXX', 'c++'),
                    '-std=c++20',
                    '-Wall',
                    '-Wextra',
                    '-Werror',
                    '-I',
                    str(root),
                    str(source),
                    '-o',
                    str(binary),
                ],
                check=True,
            )
            subprocess.run([str(binary)], check=True)

    def test_ac_hooks_and_observer_wire_hidden_predicate(self):
        hooks = (CORE / 'ac_hooks.h').read_text()
        self.assertIn('extern bool (*g_ardia_app_hidden)();', hooks)
        pip_mm = (CORE / 'ac_picture_in_picture.mm').read_text()
        start = re.search(r'void StartPictureInPictureObserver\(\) \{(.*?)\n\}', pip_mm, re.S).group(1)
        start = ' '.join(start.split())
        self.assertIn(
            '[center addObserverForName:NSApplicationWillHideNotification object:NSApp queue:nil '
            'usingBlock:^(NSNotification*) { g_app_hiding = true; }];',
            start,
        )
        reset = re.search(
            r'for \(NSNotificationName name in @\[([^\]]+)\]\) \{ '
            r'\[center addObserverForName:name object:NSApp queue:nil '
            r'usingBlock:\^\(NSNotification\*\) \{ g_app_hiding = false; \}\]; \}',
            start,
        )
        self.assertIsNotNone(reset, 'Expected the notification loop to clear g_app_hiding')
        self.assertCountEqual(
            [name.strip() for name in reset.group(1).split(',') if name.strip()],
            [
                'NSApplicationDidHideNotification',
                'NSApplicationDidUnhideNotification',
                'NSApplicationDidBecomeActiveNotification',
            ],
        )
        self.assertIn(
            'g_ardia_app_hidden = []() -> bool { return g_app_hiding || NSApp.isHidden; };',
            start,
        )


if __name__ == '__main__':
    unittest.main()
