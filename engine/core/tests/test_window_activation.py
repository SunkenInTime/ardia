from pathlib import Path
import re
import unittest

SOURCES = Path(__file__).resolve().parent.parent / 'src/ardia'
HANDS_OUT = re.compile(r'\[([^\[\]]+(?:\[[^\]]*\])?[^\[\]]*) makeKey(?:Window|AndOrderFront:nil)\]')


class WindowActivationTests(unittest.TestCase):
    def test_no_window_keeps_the_keyboard_from_a_question_that_blocks_the_app(self):
        found = 0
        for path in sorted(SOURCES.rglob('*.mm')):
            source = path.read_text()
            for call in HANDS_OUT.finditer(source):
                if call.group(1).strip() == 'question':
                    continue
                found += 1
                before, after = source[:call.start()][-200:], source[call.end():][:200]
                self.assertIn('question = NSApp.modalWindow;', before, f'{path.name}: {call.group(0)}')
                self.assertIn('[question makeKeyAndOrderFront:nil];', after, f'{path.name}: {call.group(0)}')
        self.assertGreater(found, 0)


if __name__ == '__main__':
    unittest.main()
