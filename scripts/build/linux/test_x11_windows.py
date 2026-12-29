import ctypes
import pathlib
import subprocess
import sys
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import x11_windows


def attributes(**values):
    given = {'x': 80, 'y': 90, 'width': 636, 'height': 800, 'window_class': 1, 'map_state': 2, **values}
    return x11_windows.Attributes(**given)


class ShownTest(unittest.TestCase):
    def test_reads_the_place_and_size_with_borders(self):
        self.assertEqual(
            x11_windows.shown(0x2a, 'Ardia', attributes(border_width=1)),
            {'id': '0x2a', 'name': 'Ardia', 'x': 80, 'y': 90, 'width': 638, 'height': 802, 'placesItself': False},
        )
        self.assertTrue(x11_windows.shown(1, '', attributes(override_redirect=1))['placesItself'])

    def test_leaves_out_what_the_screen_does_not_show(self):
        self.assertIsNone(x11_windows.shown(1, '', attributes(map_state=0)))
        self.assertIsNone(x11_windows.shown(1, '', attributes(map_state=1)))
        self.assertIsNone(x11_windows.shown(1, '', attributes(window_class=2)))

    @unittest.skipUnless(ctypes.sizeof(ctypes.c_void_p) == 8, 'the size is for 64 bits')
    def test_the_struct_is_as_large_as_xlibs(self):
        self.assertEqual(ctypes.sizeof(x11_windows.Attributes), 136)


class MainTest(unittest.TestCase):
    def test_a_screen_that_is_not_there_is_an_error(self):
        script = pathlib.Path(x11_windows.__file__)
        run = subprocess.run([sys.executable, '-I', script, '--display', ':99999'], capture_output=True, text=True)
        self.assertEqual((run.returncode, run.stdout), (1, ''))
        self.assertTrue(run.stderr.startswith('x11_windows.py: '), run.stderr)


if __name__ == '__main__':
    unittest.main()
