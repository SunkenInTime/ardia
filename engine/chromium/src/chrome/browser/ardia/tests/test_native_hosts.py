import pathlib
import shutil
import subprocess
import tempfile
import unittest


TESTS = pathlib.Path(__file__).resolve().parent
ROOT = TESTS.parent
SCENARIOS = TESTS / "native_hosts" / "scenarios.cc"


@unittest.skipUnless(shutil.which("clang++"), "clang++ is required")
class NativeHostsTests(unittest.TestCase):
    def test_hosts_that_stay_after_a_quit_are_ended(self):
        with tempfile.TemporaryDirectory(prefix="ardia-native-hosts-") as directory:
            executable = pathlib.Path(directory) / "hosts"
            build = subprocess.run([
                "clang++", "-std=c++20", "-Wall", "-Wextra", "-Werror", "-g",
                "-fsanitize=address,undefined", "-fno-sanitize-recover=undefined", "-fno-omit-frame-pointer",
                "-I", str(ROOT.parents[2]), str(SCENARIOS), "-o", str(executable),
            ], capture_output=True, text=True, timeout=180)
            self.assertEqual(build.returncode, 0, build.stderr)
            result = subprocess.run([str(executable)], capture_output=True, text=True, timeout=60)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertIn("native host scenarios passed", result.stdout)


if __name__ == "__main__":
    unittest.main()
