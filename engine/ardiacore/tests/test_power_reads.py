import os
from pathlib import Path
import subprocess
import tempfile
import unittest


class PowerReadsTests(unittest.TestCase):
    def test_every_order_of_notices_and_answers_ends_on_the_newest_state(self):
        tests = Path(__file__).resolve().parent
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / 'power-reads'
            subprocess.run([
                os.environ.get('CXX', 'c++'), '-std=c++20', '-Wall', '-Wextra', '-Werror',
                '-I', tests.parent / 'src', tests / 'power_reads_test.cc', '-o', binary,
            ], check=True)
            subprocess.run([binary], check=True)
