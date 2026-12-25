#ifndef CHROME_BROWSER_ARDIA_AC_PIP_CAPTION_LAYOUT_H_
#define CHROME_BROWSER_ARDIA_AC_PIP_CAPTION_LAYOUT_H_

#include <algorithm>
#include <cmath>

namespace ardia_pip_captions {

enum class Weight { kRegular, kMedium, kBold };

struct Style {
  int size = 100;
  int opacity = 76;
  Weight weight = Weight::kMedium;
  bool top = false;
  int lines = 2;

  friend bool operator==(const Style&, const Style&) = default;
};

inline constexpr int kMinSize = 75;
inline constexpr int kMaxSize = 140;
inline constexpr int kMaxLines = 3;

inline constexpr bool Allowed(const Style& style) {
  return style.size >= kMinSize && style.size <= kMaxSize &&
         style.opacity >= 0 && style.opacity <= 100 && style.lines >= 1 &&
         style.lines <= kMaxLines;
}

struct Controls {
  int top = 0;
  int bottom = 0;
  int center_top = 0;
  int center_bottom = 0;
};

inline constexpr int kPlayButton = 48;

inline Controls ChromeControls(int height) {
  constexpr int kTitleRow = 34;
  constexpr int kBottomRow = 64;
  const int center = (kTitleRow + height - kBottomRow) / 2;
  return {.top = kTitleRow,
          .bottom = kBottomRow,
          .center_top = center - kPlayButton / 2,
          .center_bottom = center + kPlayButton / 2};
}

inline Controls ArdiaControls(int height) {
  constexpr int kButtonRow = 42;
  const int raised = std::max(23, static_cast<int>(std::lround(height * 0.13)));
  return {.top = kButtonRow,
          .bottom = raised,
          .center_top = height / 2 - kPlayButton / 2,
          .center_bottom = height / 2 + kPlayButton / 2};
}

inline int FontPixels(int width, int height, int size) {
  const double fitted = std::min(width / 27.0, height / 13.5);
  const long base = std::clamp(std::lround(fitted), 12L, 34L);
  return static_cast<int>(std::lround(base * size / 100.0));
}

inline int PadX(int font) {
  return static_cast<int>(std::lround(font * 0.65));
}

inline int PadY(int font) {
  return static_cast<int>(std::lround(font * 0.2));
}

inline int TextWidth(int width, int font) {
  const int side = std::max(24, static_cast<int>(std::ceil(width * 0.08)));
  return std::max(1, width - 2 * (side + PadX(font)));
}

inline int LinesThatFit(const Style& style,
                        int height,
                        int line,
                        int pad,
                        const Controls* controls) {
  if (line <= 0) {
    return 0;
  }
  int room = height;
  if (controls) {
    room = style.top ? controls->center_top - controls->top
                     : height - controls->bottom - controls->center_bottom;
  }
  return std::clamp((room - 2 * pad) / line, 0, style.lines);
}

inline int TopOf(const Style& style,
                 int height,
                 int bubble,
                 const Controls* controls) {
  if (style.top) {
    return controls ? controls->top
                    : std::clamp(height - bubble, 0, 8);
  }
  const int margin =
      controls ? controls->bottom
               : std::max(6, static_cast<int>(std::lround(height * 0.04)));
  return std::max(0, height - margin - bubble);
}

}

#endif
