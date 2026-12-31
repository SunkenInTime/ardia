from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

REPO = Path(__file__).resolve().parents[4]
NAME = 'chromium-linux-hdr-video-reference-luminance.patch'
PATCH = REPO / 'engine/patches' / NAME

FIXTURE = r"""
#include <cassert>
#include <memory>

struct skcms_TransferFunction { float a; };
struct SkColorSpace {
  float a;
  void transferFn(skcms_TransferFunction* fn) const { fn->a = a; }
};
struct SkColorSpacePtr {
  std::shared_ptr<SkColorSpace> space;
  explicit operator bool() const { return static_cast<bool>(space); }
  SkColorSpace* operator->() const {
    assert(space && "null SkColorSpace dereferenced");
    return space.get();
  }
};
struct ColorSpace {
  enum class TransferID { PQ, HLG, BT709 };
  static constexpr float kDefaultSDRWhiteLevel = 203.f;
  TransferID transfer;
  bool full_range_rgb;
  bool valid = true;
  float reference_white = 400.f;
  bool IsValid() const { return valid; }
  TransferID GetTransferID() const { return transfer; }
  ColorSpace GetAsFullRangeRGB() const {
    return IsValid() ? ColorSpace{transfer, true, valid, reference_white} : *this;
  }
  SkColorSpacePtr ToSkColorSpace() const {
    if (!IsValid() || !full_range_rgb) return {};
    return {std::make_shared<SkColorSpace>(SkColorSpace{reference_white})};
  }
};

float GetWaylandReferenceLuminance(const ColorSpace& color_space) {
@LINES@
}

int main() {
  using enum ColorSpace::TransferID;
  for (const bool full_range_rgb : {false, true}) {
    for (const auto transfer : {PQ, HLG}) {
      const float white = transfer == PQ ? 400.f : 250.f;
      assert(GetWaylandReferenceLuminance({transfer, full_range_rgb, true, white}) == white);
      assert(GetWaylandReferenceLuminance({transfer, full_range_rgb, false}) == 203.f);
    }
    assert(GetWaylandReferenceLuminance({BT709, full_range_rgb}) == 203.f);
  }
}
"""


class LinuxHdrVideoReferenceLuminanceTests(unittest.TestCase):
    def test_only_linux_gets_the_patch(self):
        self.assertIn(f'chromium {NAME} linux', (REPO / 'engine/patches/series').read_text().splitlines())

    def test_limited_range_yuv_and_invalid_videos_have_a_reference_luminance(self):
        compiler = shutil.which('c++') or shutil.which('clang++')
        self.assertIsNotNone(compiler, 'needs a C++ compiler')
        after = '\n'.join(line[1:] for line in PATCH.read_text().splitlines()
                          if line.startswith((' ', '+')) and not line.startswith('+++'))
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'luminance.cc'
            path.write_text(FIXTURE.replace('@LINES@', after))
            binary = Path(directory) / 'luminance'
            subprocess.run([compiler, '-std=c++20', '-UNDEBUG', path, '-o', binary], check=True)
            subprocess.run([binary], check=True)


if __name__ == '__main__':
    unittest.main()
