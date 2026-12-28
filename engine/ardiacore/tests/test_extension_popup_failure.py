import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

TESTS = Path(__file__).resolve().parent
CORE = TESTS.parent / 'src/ardia/core'
SOURCE = CORE / 'ac_extension_view.mm'
BRIDGE = TESTS.parents[2] / 'crates/ardia-engine/src/macos'


class ExtensionPopupFailureTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which(os.environ.get('CXX', 'c++')), 'no C++ compiler')
    def test_a_popup_that_cannot_be_made_fails_only_its_own_call(self):
        source = SOURCE.read_text()
        start = source.index('class PendingPopup :')
        end = source.index('\nbool CloseExtensionView(', start)
        program = (TESTS / 'extension_popup_failure_test.cc').read_text()
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / 'extension-popup-failure'
            subprocess.run([
                os.environ.get('CXX', 'c++'), '-std=c++20', '-Wall', '-Wextra', '-Werror',
                '-I', TESTS, '-x', 'c++', '-', '-o', binary,
            ], input=program.replace('@@POPUPS@@', source[start:end]), text=True, check=True)
            subprocess.run([binary], check=True)

    def test_the_calls_number_goes_to_the_app_and_back(self):
        self.assertIn('@"request" : @(request)}', (CORE / 'ardiacore_hooks.mm').read_text())
        mac = (BRIDGE / 'mod.rs').read_text().split('fn open_extension_view(', 1)[1].split('\n    }', 1)[0]
        self.assertIn('let view = json!(kind);', mac)
        self.assertIn('"request": view["request"]', mac)
        bridge = (BRIDGE / 'bridge.mm').read_text()
        opens = bridge[bridge.index('@"openExtensionView" :'):bridge.index('@"restoreTab" :')]
        self.assertNotIn('respondsToSelector', opens)
        self.assertRegex(opens, r'\[window openExtensionView:[^;]+request:\(int\)OptNum\(a, @"request", 0\)\];')
        window = (CORE / 'ardiacore_window.mm').read_text()
        self.assertEqual(window.count('openExtensionView:'), 1)
        self.assertRegex(window, r'request:\(int\)request \{[^}]+\n      request\);')
