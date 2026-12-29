from pathlib import Path
import runpy
import unittest

REPO = Path(__file__).resolve().parents[4]
PATCHES = REPO / 'engine/patches'
PATCH = PATCHES / 'chromium-mac-discard-keeps-pagehide.patch'


class DiscardPagehideTest(unittest.TestCase):
    def test_every_desktop_engine_applies_the_same_guard_once(self):
        series = runpy.run_path(str(PATCHES / 'series.py'))
        windows = runpy.run_path(str(REPO / 'scripts/windows/engine/series_win.py'))
        for platform in ('mac', 'linux', 'win'):
            with self.subTest(platform=platform):
                if platform == 'win':
                    patches = [Path(path) for _, path in windows['names']()]
                else:
                    patches = [Path(step.patch) for step in series['read_series'](platform) if step.kind == 'chromium']
                self.assertEqual(patches.count(PATCH), 1)

    def test_only_urgent_retained_discards_may_skip_handlers(self):
        patch = PATCH.read_text()
        after = ' '.join(line[1:].strip() for line in patch.splitlines() if line.startswith((' ', '+ ')))
        self.assertIn('if (web_contents_discard_enabled) { allow_skip_unload = '
                      'discard_reason == ::mojom::LifecycleUnitDiscardReason::URGENT; }', after)
        self.assertIn('PagehideRestoresLocalStorageBeforeDiscard', after)


if __name__ == '__main__':
    unittest.main()
