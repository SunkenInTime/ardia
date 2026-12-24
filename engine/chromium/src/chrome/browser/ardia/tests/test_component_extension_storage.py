import pathlib
import re
import shutil
import tempfile
import unittest

from sanitized_scenarios import build_and_run


TESTS = pathlib.Path(__file__).resolve().parent
SOURCE = TESTS.parent / "ac_component_extension_storage.cc"
STUBS = TESTS / "component_extension_storage"


@unittest.skipUnless(shutil.which("clang++"), "clang++ is required")
class ComponentExtensionStorageTests(unittest.TestCase):
    def test_a_read_answers_once_and_only_for_a_component_extension(self):
        with tempfile.TemporaryDirectory(prefix="ardia-component-storage-") as scratch:
            headers = pathlib.Path(scratch) / "headers"
            for name in re.findall(r'^#include "([^"]+)"', SOURCE.read_text(), re.MULTILINE):
                header = headers / name
                header.parent.mkdir(parents=True, exist_ok=True)
                header.write_text('#include "fake_chromium.h"\n')
            build_and_run(self, [SOURCE, STUBS / "scenarios.cc"], [headers, STUBS], "component extension storage scenarios passed", scratch)


if __name__ == "__main__":
    unittest.main()
