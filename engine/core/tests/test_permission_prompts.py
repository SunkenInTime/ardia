import os
from pathlib import Path
import re
import subprocess
import tempfile
import unittest

TESTS = Path(__file__).resolve().parent
CORE = TESTS.parent / 'src/ardia/core'


class PermissionPromptTests(unittest.TestCase):
    def test_a_page_on_screen_may_ask_whatever_the_app_said_last(self):
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / 'permission-tab-shown'
            subprocess.run([
                os.environ.get('CXX', 'c++'), '-std=c++20', '-Wall', '-Wextra', '-Werror',
                '-I', TESTS.parent / 'src', TESTS / 'permission_tab_shown_test.cc', '-o', binary,
            ], check=True)
            subprocess.run([binary], check=True)

    def test_the_prompt_hook_uses_that_rule(self):
        source = (CORE / 'ac_host_visibility.mm').read_text()
        answer = re.search(r'int Answer\(content::WebContents\* contents\) \{(.*?)\n\}', source, re.S).group(1)
        self.assertRegex(answer, r'PermissionTabShown\(\s*ShownByHost\(contents\),\s*contents && contents->GetVisibility\(\) == content::Visibility::VISIBLE\)')
        self.assertIn('g_ardia_permission_tab_shown = &Answer;', source)
