#include <algorithm>
#include <cmath>
#include <cstdio>

namespace gfx {

struct Size {
  int width = 0;
  int height = 0;
};

struct Rect {
  Rect() = default;
  explicit Rect(const Size& size) : width(size.width), height(size.height) {}
  Rect(int left, int top, int wide, int high)
      : x(left), y(top), width(wide), height(high) {}
  bool operator==(const Rect&) const = default;
  bool IsEmpty() const { return width <= 0 || height <= 0; }
  int right() const { return x + width; }
  int bottom() const { return y + height; }

  int x = 0;
  int y = 0;
  int width = 0;
  int height = 0;
};

int Floor(float value) {
  const float near = std::round(value);
  return static_cast<int>(std::abs(value - near) < 0.001f ? near : std::floor(value));
}

int Ceil(float value) {
  const float near = std::round(value);
  return static_cast<int>(std::abs(value - near) < 0.001f ? near : std::ceil(value));
}

Rect ScaleToEnclosingRectIgnoringError(const Rect& rect, float scale) {
  const int left = Floor(static_cast<float>(rect.x) * scale);
  const int top = Floor(static_cast<float>(rect.y) * scale);
  return {left, top, Ceil(static_cast<float>(rect.right()) * scale) - left,
          Ceil(static_cast<float>(rect.bottom()) * scale) - top};
}

struct RoundedCornersF {
  bool IsEmpty() const { return radius <= 0; }
  float radius = 0;
};

RoundedCornersF ScaleRoundedCorners(RoundedCornersF corners, float scale) {
  return {corners.radius * scale};
}

}

struct Layer {
  const gfx::RoundedCornersF& rounded_corner_radii() const { return radii; }
  void SetClipRect(const gfx::Rect& rect) { clip = rect; }
  void SetRoundedCornerRadius(const gfx::RoundedCornersF& value) { radii = value; }
  void SetIsFastRoundedCorner(bool value) { fast = value; }

  gfx::Rect clip;
  gfx::RoundedCornersF radii;
  bool fast = false;
};

struct Window {
  Layer* layer() { return &layer_; }
  Layer layer_;
  float ui_scale = 1.f;
};

namespace gfx {
using NativeWindow = Window*;
}

struct BrowserWindowInterface {
  BrowserWindowInterface* GetWindow() { return this; }
  Window* GetNativeWindow() { return &window; }
  Window window;
};

float WaylandUiScale(gfx::NativeWindow window) {
  return window->ui_scale;
}

#include "round_page.inc"

gfx::Rect Shown(const Layer& layer, const gfx::Size& frame, float ui_scale) {
  const gfx::Rect whole =
      gfx::ScaleToEnclosingRectIgnoringError(gfx::Rect(frame), 1.f / ui_scale);
  return layer.clip.IsEmpty() ? whole : layer.clip;
}

int main() {
  const gfx::Size frame{1000, 700};
  const float asked = 16.f;
  for (int step = 32; step <= 192; ++step) {
    const float ui_scale = static_cast<float>(step) / 64.f;
    for (const gfx::Rect& clip :
         {gfx::Rect(frame), gfx::Rect(0, 0, 900, 700), gfx::Rect(37, 11, 801, 503)}) {
      BrowserWindowInterface page;
      page.window.ui_scale = ui_scale;
      RoundWaylandPage(&page, {asked}, frame, clip);
      const Layer& layer = page.window.layer_;
      const gfx::Rect shown = Shown(layer, frame, ui_scale);
      const float slack = ui_scale + 0.01f;
      const auto off = [&](int dip, int logical) {
        return std::abs(static_cast<float>(dip) * ui_scale - static_cast<float>(logical)) > slack;
      };
      if (off(shown.x, clip.x) || off(shown.y, clip.y) || off(shown.right(), clip.right()) ||
          off(shown.bottom(), clip.bottom())) {
        std::printf("text scale %g: shows %d,%d %dx%d, not %d,%d %dx%d\n",
                    static_cast<double>(ui_scale), shown.x, shown.y, shown.width, shown.height,
                    clip.x, clip.y, clip.width, clip.height);
        return 1;
      }
      if (std::abs(layer.radii.radius * ui_scale - asked) > 0.01f || !layer.fast) {
        std::printf("text scale %g: a corner of %g is drawn as %g\n", static_cast<double>(ui_scale),
                    static_cast<double>(asked), static_cast<double>(layer.radii.radius * ui_scale));
        return 1;
      }
      if (clip == gfx::Rect(frame) && !layer.clip.IsEmpty()) {
        std::puts("a whole page keeps a clip that a new text scale would leave behind");
        return 1;
      }
      RoundWaylandPage(&page, {}, frame, clip);
      if (!layer.clip.IsEmpty() || !layer.radii.IsEmpty()) {
        std::puts("a page that is square again keeps its clip or its corners");
        return 1;
      }
    }
  }
  std::puts("ok");
}
