#include <cassert>
#include <cstdio>
#include <limits>
#include <string_view>
#include <vector>

#include "ardia/linux/ac_linux_page_holes.h"

using namespace ardiacore::linux_app;

namespace {

bool Covers(const std::vector<PageShapeRect>& rects, int x, int y) {
  for (const PageShapeRect& rect : rects) {
    if (x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height) {
      return true;
    }
  }
  return false;
}

long Area(const std::vector<PageShapeRect>& rects) {
  long area = 0;
  for (const PageShapeRect& rect : rects) {
    area += static_cast<long>(rect.width) * rect.height;
  }
  return area;
}

void NoHolesLeavesThePageUnshaped() {
  assert(!PageShapeFor({0, 0, 800, 600}, {}, 1));
  assert(!PageShapeFor({100, 50, 800, 600}, {{0, 0, 90, 40, 0}}, 1));
  assert(!PageShapeFor({0, 0, 800, 600}, {{10, 10, 0, 40, 0}}, 1));
}

void ASquareMenuIsCutOutOfThePage() {
  const auto shape = PageShapeFor({200, 100, 800, 600}, {{300, 150, 100, 60, 0}}, 1);
  assert(shape);
  assert(!Covers(*shape, 100, 50));
  assert(!Covers(*shape, 199, 109));
  assert(Covers(*shape, 99, 50));
  assert(Covers(*shape, 200, 50));
  assert(Covers(*shape, 100, 49));
  assert(Covers(*shape, 100, 110));
  assert(Area(*shape) == 800L * 600 - 100L * 60);
  for (std::size_t i = 0; i < shape->size(); ++i) {
    for (std::size_t j = i + 1; j < shape->size(); ++j) {
      const PageShapeRect& a = (*shape)[i];
      const PageShapeRect& b = (*shape)[j];
      const bool apart = a.x + a.width <= b.x || b.x + b.width <= a.x ||
                         a.y + a.height <= b.y || b.y + b.height <= a.y;
      assert(apart);
    }
  }
}

void AnOverlayHangingOffThePageIsClipped() {
  const auto shape = PageShapeFor({0, 0, 400, 300}, {{-50, -20, 100, 60, 0}}, 1);
  assert(shape);
  assert(!Covers(*shape, 0, 0));
  assert(!Covers(*shape, 49, 39));
  assert(Covers(*shape, 50, 0));
  assert(Covers(*shape, 0, 40));
  assert(Area(*shape) == 400L * 300 - 50L * 40);
}

void ARoundedPanelKeepsThePageInItsCornersOnly() {
  const auto shape = PageShapeFor({0, 0, 400, 300}, {{100, 100, 100, 100, 12}}, 1);
  assert(shape);
  assert(Covers(*shape, 100, 100));
  assert(!Covers(*shape, 112, 100));
  assert(!Covers(*shape, 100, 112));
  assert(!Covers(*shape, 150, 150));
  assert(Covers(*shape, 199, 199));
  assert(!Covers(*shape, 187, 199));
  const long square = 400L * 300 - 100L * 100;
  assert(Area(*shape) > square);
  assert(Area(*shape) < square + 4L * 12 * 12);
}

void AScrimHidesTheWholePage() {
  const auto shape = PageShapeFor({0, 0, 800, 600}, {{0, 0, 800, 600, 0}}, 1);
  assert(shape && shape->empty());
}

void HiDpiHolesRoundInwardInDips() {
  const auto shape = PageShapeFor({0, 0, 1600, 1200}, {{301, 201, 199, 99, 0}}, 2);
  assert(shape);
  assert(Covers(*shape, 150, 100));
  assert(Covers(*shape, 151, 100));
  assert(!Covers(*shape, 151, 101));
  assert(!Covers(*shape, 249, 149));
  assert(Covers(*shape, 250, 149));
  assert(Covers(*shape, 249, 150));
  assert(Area(*shape) == 800L * 600 - 99L * 49);
}

int CutLeft(const std::vector<PageShapeRect>& rects, int row) {
  for (int x = 0; x < 1000; ++x) {
    if (!Covers(rects, x, row)) {
      return x;
    }
  }
  return -1;
}

int CutRight(const std::vector<PageShapeRect>& rects, int row, int from) {
  for (int x = from; x < 1000; ++x) {
    if (Covers(rects, x, row)) {
      return x;
    }
  }
  return -1;
}

void FractionalScalesNeverLeaveASeamOutsideTheOverlay() {
  constexpr double kScale = 1.25;
  for (int left = 300; left < 320; ++left) {
    for (int wide = 196; wide < 204; ++wide) {
      const auto shape = PageShapeFor({0, 0, 1000, 750}, {{static_cast<double>(left), 100, static_cast<double>(wide), 100, 0}}, kScale);
      assert(shape);
      const int row = 100;
      const int cut_left = CutLeft(*shape, row);
      const int cut_right = CutRight(*shape, row, cut_left);
      assert(cut_left > 0 && cut_right > cut_left);
      assert(cut_left * kScale >= left);
      assert(cut_left * kScale < left + kScale);
      assert(cut_right * kScale <= left + wide);
      assert(cut_right * kScale > left + wide - kScale);
    }
  }
  const auto exact = PageShapeFor({0, 0, 1100, 1100}, {{330, 330, 110, 110, 0}}, 1.1);
  assert(exact);
  assert(!Covers(*exact, 300, 300));
  assert(Covers(*exact, 299, 300));
  assert(!Covers(*exact, 399, 399));
  assert(Covers(*exact, 400, 399));
}

void HugeAndBrokenNumbersAreClampedOrSkipped() {
  const double inf = std::numeric_limits<double>::infinity();
  const double nan = std::numeric_limits<double>::quiet_NaN();
  assert(!PageShapeFor({0, 0, 800, 600}, {{1e20, 0, 10, 10, 0}}, 1));
  assert(!PageShapeFor({0, 0, 800, 600}, {{-1e20, -1e20, 10, 10, 0}}, 1));
  assert(!PageShapeFor({0, 0, 800, 600}, {{-1e20, 0, 1e20, 10, 0}}, 1));
  assert(!PageShapeFor({0, 0, 800, 600}, {{nan, 0, 10, 10, 0}, {0, inf, 10, 10, 0}, {0, 0, inf, 10, 0}, {0, 0, 10, -inf, 0}}, 1));
  const auto nan_radius = PageShapeFor({0, 0, 800, 600}, {{0, 0, 10, 10, nan}}, 1);
  assert(nan_radius && Area(*nan_radius) == 800L * 600 - 100);
  const auto scrim = PageShapeFor({0, 0, 800, 600}, {{-1e20, -1e20, 2e20, 2e20, 0}}, 1);
  assert(scrim && scrim->empty());
  const auto rounded_scrim = PageShapeFor({0, 0, 800, 600}, {{-1e20, -1e20, 2e20, 2e20, 1e20}}, 1);
  assert(rounded_scrim && rounded_scrim->empty());
  const auto giant = PageShapeFor({1e20, -1e20, 1e20, 1e20}, {{1e20, -1e20, 50, 50, 0}}, 1);
  assert(giant);
  assert(Area(*giant) == static_cast<long>(kMaxPageShapeSide) * kMaxPageShapeSide - 2500);
  assert(!PageShapeFor({0, 0, inf, 600}, {{0, 0, 10, 10, 0}}, 1));
  for (double scale : {nan, -inf, inf, 0.0, -2.0}) {
    const auto fallback = PageShapeFor({0, 0, 800, 600}, {{0, 0, 10, 10, 0}}, scale);
    assert(fallback && Area(*fallback) == 800L * 600 - 100);
  }
}

void AHoleReachingThePageEdgeCutsThroughItAtFractionalScales() {
  const auto scrim = PageShapeFor({0, 0, 1001, 751}, {{0, 0, 1001, 751, 0}}, 1.25);
  assert(scrim && scrim->empty());
  const auto past = PageShapeFor({0, 0, 1001, 751}, {{-3, -3, 1010, 760, 0}}, 1.25);
  assert(past && past->empty());
  const auto right_panel = PageShapeFor({0, 0, 1001, 751}, {{601, 0, 400, 751, 0}}, 1.25);
  assert(right_panel);
  assert(!Covers(*right_panel, 800, 0));
  assert(!Covers(*right_panel, 800, 600));
  assert(Covers(*right_panel, 480, 300));
  const auto inside = PageShapeFor({0, 0, 1001, 751}, {{301, 201, 200, 100, 0}}, 1.25);
  assert(inside);
  assert(Covers(*inside, 800, 600));
  assert(Covers(*inside, 0, 0));
}

void BandsMergeRowsThatMatch() {
  const auto shape = PageShapeFor({0, 0, 400, 300}, {{100, 100, 100, 100, 0}}, 1);
  assert(shape);
  assert(shape->size() == 4);
}

}

int main(int argc, char** argv) {
  const std::string_view only = argc > 1 ? argv[1] : "";
  auto run = [&](std::string_view name, void (*test)()) {
    if (only.empty() || only == name) {
      test();
    }
  };
  run("none", NoHolesLeavesThePageUnshaped);
  run("square", ASquareMenuIsCutOutOfThePage);
  run("clipped", AnOverlayHangingOffThePageIsClipped);
  run("rounded", ARoundedPanelKeepsThePageInItsCornersOnly);
  run("scrim", AScrimHidesTheWholePage);
  run("hidpi", HiDpiHolesRoundInwardInDips);
  run("fractional", FractionalScalesNeverLeaveASeamOutsideTheOverlay);
  run("huge", HugeAndBrokenNumbersAreClampedOrSkipped);
  run("edges", AHoleReachingThePageEdgeCutsThroughItAtFractionalScales);
  run("bands", BandsMergeRowsThatMatch);
  std::puts("ok");
  return 0;
}
