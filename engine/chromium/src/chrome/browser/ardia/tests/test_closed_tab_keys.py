import pathlib
import re
import shutil
import tempfile
import unittest

from sanitized_scenarios import build_and_run


TESTS = pathlib.Path(__file__).resolve().parent
SOURCE = TESTS.parent / "ac_tab_restore.cc"
HISTORY = TESTS.parent / "ac_tab_restore_history.cc"
FILES = TESTS.parent / "ac_tab_history_files.cc"
STUBS = TESTS / "closed_tab_keys"


def section(source, start, end):
    begin = source.index(start)
    return source[begin:source.index(end, begin)]


class ClosedTabKeysTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which("clang++"), "clang++ is required")
    def test_forgetting_keys_takes_whole_tabs_and_nothing_else(self):
        with tempfile.TemporaryDirectory(prefix="ardia-closed-tab-keys-") as scratch:
            headers = pathlib.Path(scratch) / "headers"
            for name in re.findall(r'^#include "([^"]+)"', SOURCE.read_text(), re.MULTILINE):
                header = headers / name
                header.parent.mkdir(parents=True, exist_ok=True)
                header.write_text('#include "fake_chromium.h"\n')
            build_and_run(self, [SOURCE, STUBS / "scenarios.cc"], [headers, STUBS], "closed tab keys scenarios passed", scratch)

    @unittest.skipUnless(shutil.which("clang++"), "clang++ is required")
    def test_only_the_files_of_tabs_that_arent_open_are_deleted(self):
        history, files = HISTORY.read_text(), FILES.read_text()
        body = "".join(section(source, start, "\n}\n") + "\n}\n" for source, start in (
            (files, "base::FilePath UnfinishedTabHistoryFile("), (files, "bool DeleteTabHistoryFile("),
            (history, "void DeleteTabHistory("), (history, "bool DeleteTabHistories("), (history, "void ForgetTabHistories(")))
        with tempfile.TemporaryDirectory(prefix="ardia-closed-tab-files-") as scratch:
            source = pathlib.Path(scratch) / "files.cc"
            source.write_text((STUBS / "files.cc").read_text().replace("FORGET_TAB_HISTORIES\n", body))
            build_and_run(self, [source], [STUBS], "closed tab files scenarios passed", scratch)

    def test_a_copied_tab_starts_without_its_sources_key(self):
        key = section(HISTORY.read_text(), "struct TabKeyData", "};")
        self.assertNotIn("Clone", key)


if __name__ == "__main__":
    unittest.main()
