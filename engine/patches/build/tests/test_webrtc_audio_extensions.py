import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[4]
PATCHES = REPO / 'engine/patches'
FIXTURE = Path(__file__).resolve().parent / 'fixtures/webrtc-audio-extensions'
SOURCE = 'third_party/webrtc/audio/audio_send_stream.cc'
COMPILER = shutil.which('clang++') or shutil.which('g++')
CALLS = ['nothing-moves', 'mid-moves', 'audio-level-moves', 'audio-level-takes-a-dropped-mid-number',
         'abs-send-time-takes-a-dropped-mid-number', 'mid-comes-back-under-another-number', 'numbers-are-exchanged']


def series_patches_for_the_source():
    lines = (line.split() for line in (PATCHES / 'series').read_text().splitlines())
    named = (PATCHES / fields[1] for fields in lines if fields[:1] == ['chromium'])
    return [patch for patch in named if f'+++ b/{SOURCE}\n' in patch.read_text(errors='surrogateescape')]


class RenegotiatedAudioExtensions(unittest.TestCase):
    @unittest.skipUnless(COMPILER and shutil.which('git'), 'requires a C++ compiler and git')
    def test_the_sender_stamps_the_numbers_the_last_description_gave(self):
        with tempfile.TemporaryDirectory(prefix='ardia-webrtc-audio-extensions-') as directory:
            root = Path(directory)
            shutil.copytree(FIXTURE, root, dirs_exist_ok=True)
            for patch in series_patches_for_the_source():
                applied = subprocess.run(['git', 'apply', f'--include={SOURCE}', str(patch)], cwd=root,
                                         capture_output=True, text=True, timeout=30)
                self.assertEqual(applied.returncode, 0, applied.stderr)
            built = subprocess.run([COMPILER, '-std=c++20', '-w', '-I', str(root), '-o', str(root / 'call'),
                                    str(root / 'driver.cc')], capture_output=True, text=True, timeout=300)
            self.assertEqual(built.returncode, 0, built.stderr[:4000])
            for call in CALLS:
                with self.subTest(call):
                    ran = subprocess.run([str(root / 'call'), call], capture_output=True, text=True, timeout=60)
                    self.assertEqual(ran.returncode, 0, ran.stderr + ran.stdout)


if __name__ == '__main__':
    unittest.main()
