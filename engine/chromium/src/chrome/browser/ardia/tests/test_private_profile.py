import pathlib
import re
import shutil
import tempfile
import unittest

from sanitized_scenarios import build_and_run


TESTS = pathlib.Path(__file__).resolve().parent
ROOT = TESTS.parent
REPO = ROOT.parents[5]
SOURCE = ROOT / "ac_private_profile.cc"
FAKE = """#pragma once
#include <cstdlib>
#include <iostream>
#define LOG(level) std::cerr
class Profile {
 public:
  Profile* GetPrimaryOTRProfile(bool create);
  bool guest = false;
  int type = 1;
  Profile* open = nullptr;
};
struct IncognitoModePrefs {
  enum class IncognitoModeType { kNone, kStandard, kEnterprise };
  static bool IsIncognitoTypeAllowed(Profile* profile, IncognitoModeType type) {
    return !profile->guest && profile->type == static_cast<int>(type);
  }
};
inline Profile* Profile::GetPrimaryOTRProfile(bool create) {
  if (open || !create) return open;
  if (type != 1) std::abort();
  return open = new Profile;
}
"""
SCENARIOS = """#include "fake_chromium.h"
#include "chrome/browser/ardia/ac_private_profile.h"
#define EXPECT(condition) if (!(condition)) { std::cerr << #condition << "\\n"; return 1; }
int main() {
  for (int type : {0, 2}) {
    Profile off;
    off.type = type;
    EXPECT(!ardia::OpenPrivateProfile(&off) && !off.open);
  }
  Profile guest;
  guest.guest = true;
  EXPECT(!ardia::OpenPrivateProfile(&guest) && !guest.open);
  Profile on;
  Profile* first = ardia::OpenPrivateProfile(&on);
  EXPECT(first && first == on.open);
  on.type = 0;
  EXPECT(ardia::OpenPrivateProfile(&on) == first);
  delete first;
  std::cout << "private profiles passed\\n";
}
"""


class PrivateProfileTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which("clang++"), "clang++ is required")
    def test_a_profile_whose_private_windows_are_off_is_refused_instead_of_ending_the_browser(self):
        with tempfile.TemporaryDirectory(prefix="ardia-private-profile-") as scratch:
            stubs = pathlib.Path(scratch, "stubs")
            stubs.mkdir()
            (stubs / "fake_chromium.h").write_text(FAKE)
            for name in re.findall(r'#include "([^"]+)"', SOURCE.read_text()):
                if name != "chrome/browser/ardia/ac_private_profile.h":
                    stub = stubs / name
                    stub.parent.mkdir(parents=True, exist_ok=True)
                    stub.write_text('#pragma once\n#include "fake_chromium.h"\n')
            scenarios = pathlib.Path(scratch, "scenarios.cc")
            scenarios.write_text(SCENARIOS)
            build_and_run(self, [SOURCE, scenarios], [stubs, ROOT.parents[2]], "private profiles passed", scratch)

    def test_only_the_check_creates_a_private_profile(self):
        creates = re.compile(r"GetPrimaryOTRProfile\(\s*(?!false\s*\))[^)]|GetOffTheRecordProfile\(|CreateOffTheRecordProfile\(")
        seen = 0
        for folder in ("engine/ardiacore/src", "engine/ardiacore-desktop/src", "engine/ardiacore-linux/src",
                       "engine/chromium/src", "scripts/windows/engine/src"):
            for source in (REPO / folder).rglob("*"):
                if source.suffix not in (".cc", ".mm", ".h") or source == SOURCE or "tests" in source.parts:
                    continue
                seen += 1
                self.assertNotRegex(source.read_text(), creates, f"{source}: use ardia::OpenPrivateProfile")
        self.assertGreater(seen, 300)


if __name__ == "__main__":
    unittest.main()
