#pragma once

#include <algorithm>
#include <cmath>
#include <vector>

#include "ArdiaPiPThrowMath.h"

namespace ardia_pip_zoom {

struct Rect {
  double x, y, w, h;
  double maxX() const { return x + w; }
  double maxY() const { return y + h; }
};
struct Size {
  double w, h;
};
struct Point {
  double x, y;
};

constexpr double kPerPoint = 0.004, kPerLine = 0.08;
constexpr double kDockSlop = 64;
constexpr double kMostPastEdge = ardia_pip_throw::kTuckPastEdge;
constexpr double kPinchFollow = 0.05;
constexpr double kHandOffLinger = 0.25, kHandOffTimeout = 0.6;
constexpr double kHittableHiddenAlpha = 0.01;

constexpr double kMostScrollExponent = 2, kLeastMagnifyFactor = 0.05, kMostMagnifyFactor = 4, kFarthestPointer = 1e6;
constexpr double kPinchStall = 1.0;

inline bool StartsScrollZoom(bool &commandHeld, bool fresh, bool command) {
  commandHeld = command && (fresh || commandHeld);
  return commandHeld;
}

inline double ScrollFactor(double deltaY, bool precise) {
  if (!std::isfinite(deltaY)) return 1;
  return std::exp(std::clamp((precise ? kPerPoint : kPerLine) * deltaY, -kMostScrollExponent, kMostScrollExponent));
}

inline double MagnifyFactor(double magnification) {
  if (!std::isfinite(magnification)) return 1;
  return std::clamp(1 + magnification, kLeastMagnifyFactor, kMostMagnifyFactor);
}

inline void WidthLimits(double aspect, Size minSize, Size maxSize, Rect visible, double *low, double *high) {
  *low = std::max({minSize.w, minSize.h * aspect, 1.0});
  *high = std::min({maxSize.w, maxSize.h * aspect, visible.w, visible.h * aspect});
  if (*low > *high) *low = *high;
}

inline double Anchor(double origin, double size, double next, double pointer, double low, double high) {
  double before = origin - low, after = high - (origin + size);
  if (before >= 0 && after >= 0 && std::min(before, after) <= kDockSlop) return before <= after ? origin : origin + size - next;
  double fraction = std::clamp((pointer - origin) / size, 0.0, 1.0);
  return pointer - fraction * next;
}

inline double CornerGrowth(double byX, double byY, double aspect) {
  const double squared = aspect * aspect;
  return (squared * byX + byY) / (squared + 1);
}

inline double KeptWithin(double value, double next, double origin, double size, double low, double high) {
  const double most = std::floor(next * kMostPastEdge);
  return std::clamp(value, std::max(std::min(low, origin), low - most), std::min(std::max(high, origin + size), high + most) - next);
}

inline bool Finite(Rect r) {
  return std::isfinite(r.x) && std::isfinite(r.y) && std::isfinite(r.w) && std::isfinite(r.h) && r.w > 0 && r.h > 0;
}

struct Result {
  Rect frame;
  double width;
};

inline Result Zoom(Rect frame, double width, double aspect, double factor, Point pointer, Rect visible, Size minSize,
                   Size maxSize) {
  double low, high;
  WidthLimits(aspect, minSize, maxSize, visible, &low, &high);
  double w = std::clamp(width * factor, low, high);
  double rw = std::clamp(std::round(w), std::ceil(low), std::max(std::ceil(low), std::floor(high)));
  double rh = std::round(rw / aspect);
  double x = Anchor(frame.x, frame.w, rw, pointer.x, visible.x, visible.maxX());
  double y = Anchor(frame.y, frame.h, rh, pointer.y, visible.y, visible.maxY());
  x = KeptWithin(x, rw, frame.x, frame.w, visible.x, visible.maxX());
  y = KeptWithin(y, rh, frame.y, frame.h, visible.y, visible.maxY());
  return {{std::round(x), std::round(y), rw, rh}, w};
}

struct Window {
  long number, standIn;
  Rect frame;
  Rect shown = {0, 0, 0, 0};
  bool standInClear = false;
};

inline bool UsablePointer(Point p) {
  return std::isfinite(p.x) && std::isfinite(p.y) && std::fabs(p.x) <= kFarthestPointer && std::fabs(p.y) <= kFarthestPointer;
}

inline bool KeepsStandIn(bool windowExists, bool visible, bool stashed) { return windowExists && visible && !stashed; }

inline bool WantsOtherAppPinches(bool appActive, bool zoomEnabled, bool anyZoomable) { return !appActive && zoomEnabled && anyZoomable; }

inline bool Contains(Rect r, Point p) { return p.x >= r.x && p.x < r.maxX() && p.y >= r.y && p.y < r.maxY(); }

inline long WindowUnder(const std::vector<Window> &frontToBack, Point pointer, long topmost, long eventWindow = 0) {
  if (eventWindow) {
    for (const Window &window : frontToBack)
      if (window.number == eventWindow && Contains(window.standIn ? window.shown : window.frame, pointer)) return window.number;
    return 0;
  }
  for (const Window &window : frontToBack) {
    const bool named = topmost && (topmost == window.number || (window.standIn && topmost == window.standIn));
    if (window.standIn) {
      if (Contains(window.shown, pointer) && (window.standInClear || named)) return window.number;
      continue;
    }
    if (Contains(window.frame, pointer) && named) return window.number;
  }
  return 0;
}

enum class Phase { None, Began, Changed, Ended, Cancelled };

inline bool IsTerminal(Phase phase) { return phase == Phase::Ended || phase == Phase::Cancelled; }

struct PinchLock {
  long window = 0;
  bool owned = false, elsewhere = false, stalled = false;
  long session = 0;
};

struct PinchStep {
  long window = 0;
  bool consume = false, begin = false, apply = false, end = false, cancel = false;
  long finish = 0, session = 0, finishSession = 0;
};

inline PinchStep On(const PinchLock &lock, long window, bool begin, bool apply, bool end, bool cancel) {
  PinchStep step;
  step.window = window;
  step.consume = true;
  step.begin = begin;
  step.apply = apply;
  step.end = end;
  step.cancel = cancel;
  step.session = begin ? 0 : lock.session;
  return step;
}

inline PinchStep StepPinch(PinchLock &lock, Phase phase, long under, bool lockedZooms) {
  if (phase == Phase::Began) {
    const bool finishing = lock.owned && lock.window && !lock.stalled;
    const long finish = finishing ? lock.window : 0, finishSession = finishing ? lock.session : 0;
    lock = {under, under != 0, under == 0, false, 0};
    PinchStep step = under ? On(lock, under, true, true, false, false) : PinchStep{};
    step.finish = finish;
    step.finishSession = finishSession;
    return step;
  }
  const bool ended = IsTerminal(phase);
  PinchStep step;
  if (lock.owned) {
    step.consume = true;
    if (lock.window && !lockedZooms) {
      if (!lock.stalled) step = On(lock, lock.window, false, false, false, true);
      lock.window = 0;
    } else if (lock.window && lock.stalled) {
      if (!ended) step = On(lock, lock.window, true, true, false, false);
      lock.stalled = false;
    } else if (lock.window) {
      step = On(lock, lock.window, false, phase != Phase::Cancelled, ended, false);
    }
  } else if (!lock.elsewhere && under && !ended) {
    lock = {under, true, false, false, 0};
    step = On(lock, under, true, true, false, false);
  }
  if (ended) lock = {};
  return step;
}

inline void BindSession(PinchLock &lock, long window, long session) {
  if (lock.owned && lock.window == window) lock.session = session;
}

inline PinchStep StallPinch(PinchLock &lock) {
  if (lock.elsewhere || (lock.owned && !lock.window)) {
    lock = {};
    return {};
  }
  if (!lock.owned || lock.stalled) return {};
  lock.stalled = true;
  PinchStep step;
  step.window = lock.window;
  step.end = true;
  step.session = lock.session;
  return step;
}

inline void YieldPinch(PinchLock &lock, long window) {
  if (!lock.window || (window && lock.window != window)) return;
  lock.window = 0;
  lock.stalled = false;
  lock.session = 0;
}

inline bool SameSession(long stepSession, long current) { return !stepSession || stepSession == current; }

inline PinchStep FinishPending(PinchLock &lock) {
  PinchStep step;
  if (!lock.owned || !lock.window) return step;
  if (!lock.stalled) {
    step.finish = lock.window;
    step.finishSession = lock.session;
  }
  lock.window = 0;
  lock.session = 0;
  lock.stalled = false;
  return step;
}

inline PinchStep HoldPinch(PinchLock &lock, Phase phase) {
  const bool owned = lock.owned;
  PinchStep step = FinishPending(lock);
  if (IsTerminal(phase)) {
    lock = {};
  } else if (phase == Phase::Began || !owned) {
    lock = {0, false, true, false, 0};
  }
  step.consume = owned && phase != Phase::Began;
  return step;
}

struct CornerBend {
  double current = 0, from = 0, target = 0, startedAt = 0, duration = 0;

  void start(double shown, double goal, double now, double bendDuration) {
    const double safeGoal = std::isfinite(goal) ? goal : 0;
    const double safeShown = std::isfinite(shown) ? shown : safeGoal;
    current = safeShown;
    from = safeShown;
    target = safeGoal;
    startedAt = now;
    duration = std::fabs(safeGoal - safeShown) > 1e-3 ? std::max(bendDuration, 0.0) : 0;
  }

  bool aim(double goal, double now, double bendDuration) {
    if (!std::isfinite(goal) || std::fabs(goal - target) <= 1e-3) return false;
    from = current;
    target = goal;
    startedAt = now;
    duration = std::fabs(goal - current) > 1e-3 ? std::max(bendDuration, 0.0) : 0;
    return true;
  }

  bool settled() const { return std::fabs(target - current) <= 1e-3; }

  bool advance(double now) {
    if (settled()) {
      if (current == target) return false;
      current = target;
      return true;
    }
    if (duration <= 0 || now >= startedAt + duration) {
      current = target;
      return true;
    }
    const double t = std::clamp((now - startedAt) / duration, 0.0, 1.0);
    const double eased = t < 0.5 ? 2 * t * t : 1 - std::pow(-2 * t + 2, 2) / 2;
    current = from + (target - from) * eased;
    return true;
  }
};

}
