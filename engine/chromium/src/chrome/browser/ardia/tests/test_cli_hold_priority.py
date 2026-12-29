import pathlib
import shutil
import unittest

import sanitized_scenarios


TESTS = pathlib.Path(__file__).resolve().parent
ROOT = TESTS.parent
SCENARIOS = TESTS / "cli_hold_priority"


@unittest.skipUnless(shutil.which("clang++"), "clang++ is required")
class CliHoldPriorityTests(unittest.TestCase):
    def test_only_a_tab_the_command_holds_is_raised(self):
        sanitized_scenarios.build_and_run(
            self,
            [ROOT / "ac_cli_hold_priority.cc", ROOT / "ac_cli_visible_tabs.cc", SCENARIOS / "scenarios.cc"],
            [SCENARIOS / "stubs", TESTS / "cli_fastpaths", ROOT.parents[2]],
            "held tab priority scenarios passed",
        )


if __name__ == "__main__":
    unittest.main()
