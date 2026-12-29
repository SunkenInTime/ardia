#include <cassert>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <initializer_list>

namespace gfx {

class Vector2d {
 public:
  constexpr Vector2d() = default;
  constexpr Vector2d(int x, int y) : x_(x), y_(y) {}
  int x() const { return x_; }
  int y() const { return y_; }
  Vector2d operator-() const { return {-x_, -y_}; }

 private:
  int x_ = 0;
  int y_ = 0;
};

class Vector2dF {
 public:
  constexpr Vector2dF(float x, float y) : x_(x), y_(y) {}
  float x() const { return x_; }
  float y() const { return y_; }

 private:
  float x_;
  float y_;
};

Vector2dF ScaleVector2d(const Vector2dF& vector, float scale) {
  return {vector.x() * scale, vector.y() * scale};
}

Vector2d ToRoundedVector2d(const Vector2dF& vector) {
  return {static_cast<int>(std::lround(vector.x())), static_cast<int>(std::lround(vector.y()))};
}

}

struct State {
  float ui_scale = 1.f;
};

class WaylandHostedWindow {
 public:
  WaylandHostedWindow(gfx::Vector2d offset, float ui_scale) : offset_in_host_(offset), state_{ui_scale} {}
  const State& applied_state() const { return state_; }
  gfx::Vector2d GetWindowGeometryOffsetInDIP() const;

 private:
  gfx::Vector2d offset_in_host_;
  State state_;
};

#include "hosted_offset.inc"

int PopupInHost(int click_in_page, int offset, float ui_scale) {
  const int click_dip = static_cast<int>(std::floor(static_cast<float>(click_in_page) / ui_scale));
  return static_cast<int>(std::floor(static_cast<float>(click_dip - offset) * ui_scale));
}

int main() {
  for (int step = 32; step <= 192; ++step) {
    const float ui_scale = static_cast<float>(step) / 64.f;
    const int slack = static_cast<int>(std::ceil(1.5f * ui_scale)) + 1;
    for (const int page_x : {0, 9, 160, 361, 1200}) {
      for (const int page_y : {0, 9, 47, 88}) {
        const gfx::Vector2d offset =
            WaylandHostedWindow({page_x, page_y}, ui_scale).GetWindowGeometryOffsetInDIP();
        for (const int click : {0, 33, 250, 777}) {
          const int off_x = std::abs(PopupInHost(click, offset.x(), ui_scale) - (page_x + click));
          const int off_y = std::abs(PopupInHost(click, offset.y(), ui_scale) - (page_y + click));
          if (off_x > slack || off_y > slack) {
            std::printf("text scale %g, page at %d,%d, click %d: popup is off by %d,%d\n",
                        static_cast<double>(ui_scale), page_x, page_y, click, off_x, off_y);
            return 1;
          }
        }
        if (step == 64) {
          assert(offset.x() == -page_x && offset.y() == -page_y);
        }
      }
    }
  }
  std::puts("ok");
}
