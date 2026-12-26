import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from support import ROOT, SOURCE


SWITCHES = SOURCE / 'ardia/core/ac_launch_switches_linux.cc'
CALL = 'linux_core_dumps::KeepMemoryOutOfCoreDumps('


class CoreDumpTest(unittest.TestCase):
    def test_the_filter_rules_and_a_setting_that_cannot_be_written(self):
        with tempfile.TemporaryDirectory() as scratch:
            binary = Path(scratch) / 'core_dump_policy_test'
            subprocess.run([shutil.which('clang++') or 'c++', '-std=c++20', '-Wall', '-Wextra', '-Werror', '-I', str(SOURCE),
                            str(ROOT / 'tests/core_dump_policy_test.cc'), '-o', str(binary)], check=True)
            subprocess.run([str(binary), scratch], check=True)

    def test_every_child_process_sets_its_own_filter_and_the_main_process_never_does(self):
        source = SWITCHES.read_text()
        self.assertEqual(source.count(CALL), 1)
        launch = source[source.index('void InitializeLinuxLaunchConfig() {'):]
        child = launch.index('if (CommandLine().HasSwitch(switches::kProcessType)) {')
        self.assertLess(launch.index('std::exchange(OriginalLaunchArgs(), {})'), child)
        returns = launch.index('return;', child)
        self.assertLess(child, launch.index(CALL))
        self.assertLess(launch.index(CALL), returns)
        self.assertNotIn('}', launch[child:launch.index(CALL)])


if __name__ == '__main__':
    unittest.main()
