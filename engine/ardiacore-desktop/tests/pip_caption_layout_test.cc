#include <iostream>

#include "chrome/browser/ardia/ac_pip_caption_layout.h"

namespace {

using namespace ardia_pip_captions;

int failures = 0;

void Check(bool passed, int line, const char* what) {
  if (!passed) {
    ++failures;
    std::cerr << "pip_caption_layout_test.cc:" << line << ": expected " << what << "\n";
  }
}

#define CHECK_THAT(what) Check((what), __LINE__, #what)

void EveryBubbleStaysInTheWindowAndOffTheControls() {
  for (int height = 80; height <= 1200; height += 7) {
    const int width = height * 16 / 9;
    for (int size : {kMinSize, 100, kMaxSize}) {
      const int font = FontPixels(width, height, size);
      const int line = font * 13 / 10;
      const int pad = PadY(font);
      CHECK_THAT(font >= 9 && font <= 48);
      CHECK_THAT(TextWidth(width, font) >= 1 && TextWidth(width, font) < width);
      for (bool top : {false, true}) {
        for (int lines = 1; lines <= kMaxLines; ++lines) {
          const Style style = {.size = size, .top = top, .lines = lines};
          const int free = LinesThatFit(style, height, line, pad, nullptr);
          CHECK_THAT(free >= 1 && free <= lines);
          const int free_bubble = free * line + 2 * pad;
          const int free_top = TopOf(style, height, free_bubble, nullptr);
          CHECK_THAT(free_top >= 0 && free_top + free_bubble <= height);
          for (const Controls& controls : {ChromeControls(height), ArdiaControls(height)}) {
            const int shown = LinesThatFit(style, height, line, pad, &controls);
            CHECK_THAT(shown >= 0 && shown <= lines);
            if (shown == 0) {
              continue;
            }
            const int bubble = shown * line + 2 * pad;
            const int at = TopOf(style, height, bubble, &controls);
            if (top) {
              CHECK_THAT(at >= controls.top && at + bubble <= controls.center_top);
            } else {
              CHECK_THAT(at >= controls.center_bottom && at + bubble <= height - controls.bottom);
            }
          }
        }
      }
    }
  }
}

void ALargeWindowShowsEveryLineBesideItsControls() {
  const Style style = {.lines = 3};
  const Controls chrome = ChromeControls(720);
  CHECK_THAT(LinesThatFit(style, 720, 40, 7, &chrome) == 3);
  const Controls small = ChromeControls(150);
  CHECK_THAT(LinesThatFit(style, 150, 16, 2, &small) == 0);
}

void OnlyTheSettingsRangeIsAllowed() {
  CHECK_THAT(Allowed({}));
  CHECK_THAT(!Allowed({.size = 74}) && !Allowed({.size = 141}));
  CHECK_THAT(!Allowed({.opacity = -1}) && !Allowed({.opacity = 101}));
  CHECK_THAT(!Allowed({.lines = 0}) && !Allowed({.lines = 4}));
}

}

int main() {
  EveryBubbleStaysInTheWindowAndOffTheControls();
  ALargeWindowShowsEveryLineBesideItsControls();
  OnlyTheSettingsRangeIsAllowed();
  if (failures == 0) {
    std::cout << "ok\n";
  }
  return failures == 0 ? 0 : 1;
}
