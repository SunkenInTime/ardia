import pathlib
import re
import shutil
import unittest

from sanitized_scenarios import build_and_run


TESTS = pathlib.Path(__file__).resolve().parent
ROOT = TESTS.parent
STUBS = TESTS / "container_partitions"


class ContainerPartitionTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which("clang++"), "clang++ is required")
    def test_container_tabs_start_in_their_own_partition_whatever_they_load_first(self):
        sources = [ROOT / name for name in ["ac_container_clears.cc", "ac_container_partitions.cc"]]
        build_and_run(self, [*sources, STUBS / "scenarios.cc"], [STUBS, ROOT.parents[2]], "container partition scenarios passed")

    def test_background_container_call_sites_pass_initially_hidden(self):
        engine = ROOT.parents[4]
        hosts = {
            "core/src/ardia/core/ardiacore_window.mm": "!foreground",
            "desktop/src/ardia/desktop/ac_desktop_host_core.cc": "true",
            "linux/src/ardia/linux/ac_linux_host.cc": "true",
        }
        for path, visibility in hosts.items():
            with self.subTest(path=path):
                source = (engine / path).read_text()
                calls = re.findall(r"ardia::NewContainerContents\s*\(([^;]+)\);", source)
                self.assertEqual([args.split(",")[-1].strip() for args in calls], [visibility])


if __name__ == "__main__":
    unittest.main()
