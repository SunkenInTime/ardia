import pathlib
import shutil
import subprocess
import unittest

from sanitized_scenarios import build_and_run


TESTS = pathlib.Path(__file__).resolve().parent
ROOT = TESTS.parent
STUBS = TESTS / "cli_fastpaths"


@unittest.skipUnless(shutil.which("clang++"), "clang++ is required")
class CliFastpathsTests(unittest.TestCase):
    def run_scenarios(self, sources, passed):
        build_and_run(self, sources, [STUBS, ROOT.parents[2]], passed)

    def test_token_commands_dispatch_the_canonical_bytes_they_were_validated_as(self):
        self.run_scenarios(
            [ROOT / "ac_cli_token_command.cc", STUBS / "token_command_scenarios.cc"],
            "token command scenarios passed",
        )

    def test_cdp_session_drops_events_without_copying_them_and_holds_a_queued_byte_budget(self):
        self.run_scenarios(
            [ROOT / "ac_cli_cdp.cc", STUBS / "cdp_session_scenarios.cc"],
            "cdp session fastpaths passed",
        )

    def test_page_reads_hit_probes_clicks_and_settles_take_their_fast_paths(self):
        self.run_scenarios(
            [
                ROOT / "ac_cli_page_model.cc",
                ROOT / "ac_cli_mojo_snapshot.cc",
                ROOT / "ac_cli_mojo_hit_probe.cc",
                ROOT / "ac_cli_page_reader.cc",
                ROOT / "ac_cli_hit_tester.cc",
                ROOT / "ac_cli_hit_probe.cc",
                ROOT / "ac_cli_tab_ops.cc",
                ROOT / "ac_cli_tab_ops_click.cc",
                ROOT / "ac_cli_tab_probe_cache.cc",
                ROOT / "ac_cli_settle.cc",
                ROOT / "ac_cli_settle_calls.cc",
                STUBS / "scenarios.cc",
            ],
            "cli fastpaths scenarios passed",
        )


@unittest.skipUnless(shutil.which("node"), "node is required")
class HitProbeScriptsTests(unittest.TestCase):
    def test_a_hit_on_a_pseudo_element_counts_as_the_element_that_draws_it(self):
        result = subprocess.run(["node", str(TESTS / "hit_probe_scripts.mjs")], capture_output=True, text=True, timeout=60)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("hit probe scripts passed", result.stdout)


if __name__ == "__main__":
    unittest.main()
