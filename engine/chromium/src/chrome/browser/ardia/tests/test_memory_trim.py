import pathlib
import re
import shutil
import tempfile
import unittest

from sanitized_scenarios import build_and_run


TESTS = pathlib.Path(__file__).resolve().parent
SOURCE = TESTS.parent / "ac_memory.cc"


@unittest.skipUnless(shutil.which("clang++"), "clang++ is required")
class MemoryTrimTests(unittest.TestCase):
    def test_desktop_trim_reclaims_only_idle_caches_on_their_own_sequences(self):
        with tempfile.TemporaryDirectory(prefix="ardia-trim-") as scratch:
            headers = pathlib.Path(scratch, "headers")
            for name in re.findall(r'^#include "([^"]+)"', SOURCE.read_text(), re.MULTILINE):
                header = headers / name
                header.parent.mkdir(parents=True, exist_ok=True)
                header.touch()
            for platform in ("IS_LINUX", "IS_WIN"):
                with self.subTest(platform=platform):
                    (headers / "build/build_config.h").write_text(
                        f"#define {platform} 1\n#define BUILDFLAG(flag) (flag)\n"
                    )
                    build_and_run(self, [TESTS / "memory_trim/scenarios.cc"], [headers, SOURCE.parents[3]],
                                  "cache trim passed", scratch)


if __name__ == "__main__":
    unittest.main()
