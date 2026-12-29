#include "ArdiaPiPZoomMath.h"

#include <cassert>
#include <cstdio>
#include <limits>

using namespace ardia_pip_zoom;

int main() {
  const Rect screen{-1920, -140, 1920, 1050};
  const Rect frame{-16 - 480, -124, 480, 270};
  const Point pointer{-180, -30};
  const Size minimum{280, 160}, maximum{1150, 700};
  const double aspect = 16.0 / 9.0;

  bool heldCommand = false;
  for (int pattern = 0; pattern < 16; ++pattern) {
    bool wanted = true;
    for (int i = 0; i < 4; ++i) {
      const bool command = pattern & (1 << i);
      wanted = wanted && command;
      assert(StartsScrollZoom(heldCommand, i == 0, command) == wanted);
    }
  }

  PinchLock lock;
  auto began = StepPinch(lock, Phase::Changed, 40, false);
  assert(began.window == 40 && began.begin && began.apply && began.consume);
  BindSession(lock, 40, 9);
  auto next = StepPinch(lock, Phase::Changed, 41, true);
  assert(next.window == 40 && next.session == 9 && next.apply && !next.begin);
  auto end = StepPinch(lock, Phase::Ended, 0, true);
  assert(end.window == 40 && end.session == 9 && end.apply && end.end && !lock.owned);

  assert(!StepPinch(lock, Phase::Began, 0, false).consume);
  assert(!StepPinch(lock, Phase::Changed, 40, true).consume);
  assert(!StepPinch(lock, Phase::Ended, 40, true).consume);
  assert(!StepPinch(lock, Phase::Ended, 40, true).consume);
  assert(!StepPinch(lock, Phase::Cancelled, 40, true).consume);

  began = StepPinch(lock, Phase::None, 40, false);
  assert(began.begin && began.consume);
  BindSession(lock, 40, 10);
  next = StallPinch(lock);
  assert(next.window == 40 && next.session == 10 && next.end);
  next = StepPinch(lock, Phase::None, 0, true);
  assert(next.window == 40 && next.begin && next.apply);
  BindSession(lock, 40, 11);
  end = StepPinch(lock, Phase::Cancelled, 0, true);
  assert(end.window == 40 && end.session == 11 && !end.apply && end.end && !lock.owned);

  StepPinch(lock, Phase::Began, 40, true);
  BindSession(lock, 40, 12);
  next = StepPinch(lock, Phase::Changed, 41, false);
  assert(next.window == 40 && next.cancel && next.consume);
  assert(!StepPinch(lock, Phase::Ended, 41, false).apply);
  assert(StepPinch(lock, Phase::Changed, 41, false).begin);
  lock = {};

  for (Phase first : {Phase::Began, Phase::Changed, Phase::None}) {
    assert(!HoldPinch(lock, first).consume);
    assert(!StepPinch(lock, Phase::Changed, 40, true).consume);
    assert(!StepPinch(lock, Phase::Ended, 40, true).consume);
    assert(StepPinch(lock, Phase::Changed, 40, false).begin);
    lock = {};
  }

  StepPinch(lock, Phase::Began, 40, true);
  BindSession(lock, 40, 13);
  YieldPinch(lock, 40);
  assert(StepPinch(lock, Phase::Changed, 41, false).consume && !lock.window);
  assert(!StallPinch(lock).end && !lock.owned);
  assert(StepPinch(lock, Phase::Changed, 41, false).begin);

  const std::vector<Window> windows{
      {40, 0, frame}, {41, 0, {-450, -100, 300, 200}}};
  assert(WindowUnder(windows, pointer, 41) == 41);
  assert(WindowUnder(windows, pointer, 41, 40) == 40);
  assert(WindowUnder(windows, {-20, 200}, 0, 40) == 0);
  assert(WindowUnder(windows, pointer, 99) == 0);
  const std::vector<Window> through_stand_in{
      {40, 50, frame, {-350, -124, 334, 188}, false}};
  assert(WindowUnder(through_stand_in, {-400, 0}, 40, 40) == 0);
  assert(WindowUnder(through_stand_in, pointer, 50) == 40);

  assert(MagnifyFactor(0.0) == 1.0);
  assert(MagnifyFactor(0.25) == 1.25);
  assert(MagnifyFactor(-0.25) == 0.75);
  assert(MagnifyFactor(std::numeric_limits<double>::infinity()) == 1.0);
  assert(MagnifyFactor(std::numeric_limits<double>::quiet_NaN()) == 1.0);
  const auto bigger = Zoom(frame, frame.w, aspect, MagnifyFactor(0.25), pointer, screen, minimum, maximum);
  assert(bigger.frame.w == 600 && std::abs(bigger.frame.h - bigger.frame.w / aspect) <= 0.5);
  assert(bigger.frame.maxX() == frame.maxX() && bigger.frame.y == frame.y);
  const auto smaller = Zoom(frame, frame.w, aspect, MagnifyFactor(-0.99), pointer, screen, minimum, maximum);
  assert(smaller.frame.w == 285 && smaller.frame.h == 160);
  const auto large = Zoom(frame, frame.w, aspect, MagnifyFactor(10), pointer, screen, minimum, maximum);
  assert(large.frame.w == maximum.w && large.frame.h <= maximum.h);
  const Rect smallScreen{-500, -80, 500, 400};
  const auto bounded = Zoom(frame, frame.w, aspect, MagnifyFactor(2), pointer, smallScreen, minimum, maximum);
  assert(bounded.frame.x >= smallScreen.x && bounded.frame.maxX() <= smallScreen.maxX());
  assert(bounded.frame.y >= frame.y && bounded.frame.maxY() <= smallScreen.maxY());

  CornerBend bend;
  bend.start(7.5, 9.0, 10.0, 0.2);
  assert(bend.current == 7.5 && !bend.settled());
  assert(!bend.aim(9.0, 10.02, 0.2));
  assert(bend.advance(10.0));
  assert(std::abs(bend.current - 7.5) < 1e-9);
  assert(bend.advance(10.1));
  assert(bend.current > 7.5 && bend.current < 9.0 && !bend.settled());
  assert(bend.advance(10.2));
  assert(bend.current == 9.0 && bend.settled());
  assert(!bend.advance(10.25));
  assert(bend.aim(6.0, 10.3, 0.2));
  assert(!bend.settled());
  assert(bend.advance(10.4));
  assert(bend.current < 9.0 && bend.current > 6.0);
  assert(bend.advance(10.5));
  assert(bend.current == 6.0 && bend.settled());

  CornerBend flat;
  flat.start(9.0, 9.0, 1.0, 0.2);
  assert(flat.settled() && !flat.advance(1.05));

  std::puts("pip-zoom: ok");
}
