#include <cassert>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <deque>
#include <functional>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <vector>

#define CHECK(condition, ...) assert(condition)

namespace base {
struct TimeDelta {
  double seconds = 0;
  bool is_negative() const { return seconds < 0; }
  float InSecondsF() const { return static_cast<float>(seconds); }
  bool operator>(const TimeDelta& other) const { return seconds > other.seconds; }
};
struct TimeTicks {
  double seconds = 0;
  TimeDelta operator-(const TimeTicks& other) const { return {seconds - other.seconds}; }
};
inline TimeDelta Milliseconds(double value) { return {value / 1000}; }
struct NotFatalUntil {
  enum Milestone { M163 };
};
struct Closure {
  std::function<void()> run;
  bool is_null() const { return !run; }
  void Run() && { run(); }
};
inline Closure NullCallback() { return {}; }
template <typename F, typename... Args>
Closure BindOnce(F run, Args... args) {
  return {[=] { run(args...); }};
}
template <typename T>
struct WeakPtr {
  std::weak_ptr<T*> flag;
  WeakPtr() = default;
  WeakPtr(std::nullptr_t) {}
  WeakPtr(const std::shared_ptr<T*>& held) : flag(held) {}
  explicit operator bool() const { return !flag.expired(); }
  T* get() const {
    auto held = flag.lock();
    return held ? *held : nullptr;
  }
};
}

namespace gfx {
struct Vector2dF {
  float dx = 0;
  float dy = 0;
  Vector2dF() = default;
  Vector2dF(float x, float y) : dx(x), dy(y) {}
  float x() const { return dx; }
  float y() const { return dy; }
};
struct PointF {
  float x = 0;
  float y = 0;
};
inline Vector2dF ToRoundedVector2d(const Vector2dF& value) {
  return {std::round(value.x()), std::round(value.y())};
}
}

enum { WL_POINTER_AXIS_VERTICAL_SCROLL = 0, WL_POINTER_AXIS_HORIZONTAL_SCROLL = 1 };
enum : uint32_t {
  WL_POINTER_AXIS_SOURCE_WHEEL = 0,
  WL_POINTER_AXIS_SOURCE_FINGER = 1,
  WL_POINTER_AXIS_SOURCE_CONTINUOUS = 2,
  WL_POINTER_AXIS_SOURCE_WHEEL_TILT = 3,
};

namespace wl {
enum class EventDispatchPolicy { kImmediate, kOnFrame };
}

namespace ui {

constexpr int kPointerScrollDataSetMaxSize = 3;
constexpr int kFlingStartTimeoutMs = 200;
constexpr int kGestureScrollFingerCount = 2;
bool IsWaylandUnscaledTouchpadScrollingEnabled() { return false; }
double GetWaylandUnscaledTouchpadScrollingNewFactor() { return 1; }

enum class EventType { kMouseEntered, kMouseExited, kMouseWheel, kScroll, kScrollFlingStart, kScrollFlingCancel };

struct Event {
  EventType type;
  float x;
  float y;
  Event(EventType kind, float across, float down) : type(kind), x(across), y(down) {}
  virtual ~Event() = default;
};
struct MouseEvent : Event {
  MouseEvent(EventType kind, gfx::PointF, gfx::PointF, base::TimeTicks, int, int) : Event(kind, 0, 0) {}
};
struct MouseWheelEvent : Event {
  static constexpr int kWheelDelta = 120;
  MouseWheelEvent(gfx::Vector2dF offset, gfx::PointF, gfx::PointF, base::TimeTicks, int, int)
      : Event(EventType::kMouseWheel, offset.x(), offset.y()) {}
};
struct ScrollEvent : Event {
  ScrollEvent(EventType kind, gfx::PointF, gfx::PointF, base::TimeTicks, int, float dx, float dy, float, float, int)
      : Event(kind, dx, dy) {}
};

struct WaylandWindow {
  std::shared_ptr<WaylandWindow*> alive = std::make_shared<WaylandWindow*>(this);
  std::vector<Event> heard;
  base::WeakPtr<WaylandWindow> AsWeakPtr() { return base::WeakPtr<WaylandWindow>(alive); }
};

struct WaylandWindowManager {
  WaylandWindow* focused = nullptr;
  WaylandWindow* GetCurrentPointerFocusedWindow() { return focused; }
  void SetPointerFocusedWindow(WaylandWindow* window) { focused = window; }
  WaylandWindow* located_events_grabber() { return nullptr; }
};

struct WaylandConnection {
  bool IsDragInProgress() { return false; }
};

struct WaylandEventSource {
  struct PointerScrollData {
    std::optional<uint32_t> axis_source;
    float dx = 0;
    float dy = 0;
    base::TimeDelta dt;
    bool is_axis_stop = false;
    bool is_high_resolution = false;
    std::optional<base::TimeTicks> timestamp;
  };
  struct FrameData {
    template <typename E>
    FrameData(const E& heard, base::Closure done) : event(std::make_unique<E>(heard)), completion_cb(std::move(done)) {}
    std::unique_ptr<Event> event;
    base::Closure completion_cb;
  };

  void OnPointerFocusChanged(WaylandWindow* window, const gfx::PointF& location, base::TimeTicks timestamp,
                             wl::EventDispatchPolicy dispatch_policy);
  void OnPointerAxisEvent(const gfx::Vector2dF& offset, std::optional<base::TimeTicks> timestamp, bool is_high_resolution);
  void OnPointerFrameEvent();
  void OnPointerAxisSourceEvent(uint32_t axis_source);
  void OnPointerAxisStopEvent(uint32_t axis, base::TimeTicks timestamp);
  gfx::Vector2dF ComputeFlingVelocity();
  void EnsurePointerScrollData(const std::optional<base::TimeTicks>& timestamp);
  void ProcessPointerScrollData();
  void ReleasePressedPointerButtons(WaylandWindow*, base::TimeTicks) {}
  void SetTargetAndDispatchEvent(Event* event, WaylandWindow* window) {
    if (event->type != EventType::kMouseEntered && event->type != EventType::kMouseExited) window->heard.push_back(*event);
  }
  base::TimeTicks EventTimeForNow() { return now; }

  base::TimeTicks now{1};
  WaylandWindowManager manager;
  WaylandWindowManager* window_manager_ = &manager;
  WaylandConnection connection;
  WaylandConnection* connection_ = &connection;
  base::WeakPtr<WaylandWindow> wl_pointer_focused_window_;
  bool pending_focus_loss_release_ = false;
  bool is_fling_active_ = false;
  int pointer_flags_ = 0;
  int keyboard_modifiers_ = 0;
  gfx::PointF pointer_location_;
  base::TimeTicks last_pointer_frame_time_{1};
  std::optional<PointerScrollData> pointer_scroll_data_;
  std::deque<PointerScrollData> pointer_scroll_data_set_;
  std::deque<std::unique_ptr<FrameData>> pointer_frames_;
};

#include "wayland_event_source_patched.inc"

}

using ui::EventType;

struct Pointer {
  ui::WaylandEventSource source;

  void Over(ui::WaylandWindow* window) {
    source.OnPointerFocusChanged(window, {}, source.now, wl::EventDispatchPolicy::kImmediate);
  }
  void Frame() {
    source.now.seconds += 0.01;
    source.OnPointerFrameEvent();
  }
  void WheelBeforeFrame(float steps) {
    source.OnPointerAxisSourceEvent(WL_POINTER_AXIS_SOURCE_WHEEL);
    source.OnPointerAxisEvent({0, steps * 120}, source.now, false);
  }
  void Wheel(float steps) {
    WheelBeforeFrame(steps);
    Frame();
  }
  void Fingers(float distance) {
    source.OnPointerAxisSourceEvent(WL_POINTER_AXIS_SOURCE_FINGER);
    source.OnPointerAxisEvent({0, distance}, source.now, false);
    Frame();
  }
  void LiftBeforeFrame() {
    source.OnPointerAxisSourceEvent(WL_POINTER_AXIS_SOURCE_FINGER);
    source.OnPointerAxisStopEvent(WL_POINTER_AXIS_VERTICAL_SCROLL, source.now);
  }
  void Lift() {
    LiftBeforeFrame();
    Frame();
  }
};

void Expect(bool holds, const std::string& what) {
  if (holds) return;
  std::cout << "wrong: " << what << "\n";
  std::exit(1);
}

float Total(const ui::WaylandWindow& page, EventType type) {
  float total = 0;
  for (const auto& event : page.heard) total += event.type == type ? event.y : 0;
  return total;
}

int main() {
  {
    Pointer pointer;
    ui::WaylandWindow page;
    for (int step = 0; step < 12; ++step) pointer.Wheel(-1);
    pointer.Over(&page);
    pointer.Frame();
    Expect(page.heard.empty(), "wheel steps over another window reached the page");
    pointer.Wheel(-1);
    Expect(page.heard.size() == 1 && Total(page, EventType::kMouseWheel) == -120, "one step on the page scrolls it one step");
    pointer.Over(nullptr);
    pointer.Wheel(-1);
    pointer.Over(&page);
    pointer.Wheel(1);
    Expect(page.heard.size() == 2 && Total(page, EventType::kMouseWheel) == 0, "leaving and coming back keeps only the page's own steps");
  }
  {
    Pointer pointer;
    ui::WaylandWindow page;
    for (int step = 0; step < 3; ++step) pointer.Fingers(-20);
    pointer.Over(&page);
    pointer.Lift();
    Expect(Total(page, EventType::kScroll) == 0, "a touchpad scroll over another window reached the page");
    Expect(Total(page, EventType::kScrollFlingStart) == 0, "a touchpad scroll over another window flung the page");
  }
  {
    Pointer pointer;
    ui::WaylandWindow page;
    pointer.Over(&page);
    for (int step = 0; step < 3; ++step) pointer.Fingers(-20);
    pointer.Lift();
    Expect(Total(page, EventType::kScroll) == -60, "a touchpad scroll on the page scrolls it");
    Expect(Total(page, EventType::kScrollFlingStart) < 0, "lifting the fingers flings the page");
    pointer.Over(nullptr);
    pointer.Fingers(-20);
    pointer.Over(&page);
    pointer.Fingers(-20);
    int cancelled = 0;
    for (const auto& event : page.heard) cancelled += event.type == EventType::kScrollFlingCancel;
    Expect(cancelled == 1, "the next scroll on the page still stops its fling");
  }
  {
    Pointer pointer;
    ui::WaylandWindow page;
    pointer.Over(&page);
    for (int step = 0; step < 3; ++step) pointer.Fingers(-20);
    pointer.Over(nullptr);
    pointer.Lift();
    pointer.Over(&page);
    pointer.Lift();
    Expect(Total(page, EventType::kScrollFlingStart) == 0, "a scroll that ended over another window flung the page later");
  }
  {
    Pointer pointer;
    ui::WaylandWindow page;
    pointer.Over(&page);
    pointer.WheelBeforeFrame(-1);
    pointer.Over(nullptr);
    Expect(Total(page, EventType::kMouseWheel) == -120, "a step made on the page just before the pointer left it was lost");
    pointer.Frame();
    pointer.Over(&page);
    pointer.Frame();
    Expect(page.heard.size() == 1, "the page's last step arrived twice");
  }
  {
    Pointer pointer;
    ui::WaylandWindow page;
    pointer.Over(&page);
    for (int step = 0; step < 3; ++step) pointer.Fingers(-20);
    pointer.source.now.seconds += 0.01;
    pointer.LiftBeforeFrame();
    pointer.Over(nullptr);
    pointer.Frame();
    Expect(Total(page, EventType::kScrollFlingStart) < 0, "a fling started just before the pointer left the page was lost");
  }
  {
    Pointer pointer;
    ui::WaylandWindow page;
    pointer.WheelBeforeFrame(-1);
    pointer.Over(&page);
    pointer.Frame();
    Expect(page.heard.empty(), "a step made just before the pointer entered the page reached it");
  }
  {
    Pointer pointer;
    ui::WaylandWindow page;
    pointer.Over(&page);
    for (int step = 0; step < 3; ++step) pointer.Fingers(-20);
    pointer.Over(nullptr);
    pointer.LiftBeforeFrame();
    pointer.Over(&page);
    pointer.Frame();
    pointer.Lift();
    Expect(Total(page, EventType::kScrollFlingStart) == 0, "a scroll that ended just before the pointer came back flung the page later");
  }
  {
    Pointer pointer;
    ui::WaylandWindow first;
    ui::WaylandWindow second;
    pointer.Over(&first);
    for (int step = 0; step < 3; ++step) pointer.Fingers(-20);
    pointer.Over(nullptr);
    pointer.Over(&second);
    pointer.Lift();
    Expect(Total(second, EventType::kScrollFlingStart) == 0, "a scroll on one page flung another");
    for (int step = 0; step < 3; ++step) pointer.Fingers(-20);
    pointer.Lift();
    Expect(Total(second, EventType::kScrollFlingStart) < 0, "the second page's own scroll flings it");
  }
  {
    Pointer pointer;
    ui::WaylandWindow page;
    pointer.Over(&page);
    for (int step = 0; step < 3; ++step) pointer.Fingers(-20);
    pointer.source.now.seconds += 0.5;
    pointer.Frame();
    pointer.Lift();
    const float velocity = Total(page, EventType::kScrollFlingStart);
    Expect(velocity == 0, "lifting after a pause restarted the scroll at " + std::to_string(velocity));
  }
  for (int samples = 0; samples <= ui::kPointerScrollDataSetMaxSize; ++samples) {
    for (bool wheel : {false, true}) {
      for (bool pause : {false, true}) {
        for (bool extra_frame : {false, true}) {
          Pointer pointer;
          ui::WaylandWindow page;
          pointer.Over(&page);
          pointer.source.now.seconds += 120;
          for (int i = 0; i < samples; ++i) {
            if (wheel) pointer.Wheel(-1);
            else pointer.Fingers(-20);
          }
          if (pause) pointer.source.now.seconds += 0.5;
          if (extra_frame) pointer.Frame();
          pointer.Lift();
          const float velocity = Total(page, EventType::kScrollFlingStart);
          const bool flick = samples >= 2 && !wheel && !pause;
          Expect(flick ? std::abs(velocity + 2000) < 1 : velocity == 0,
                 "a fling needs recent finger movement, got " + std::to_string(velocity));
          pointer.Lift();
          Expect(Total(page, EventType::kScrollFlingStart) == velocity, "a second stop replayed old motion");
          pointer.Fingers(1);
          pointer.Lift();
          Expect(Total(page, EventType::kScrollFlingStart) == velocity, "a new nudge reused the last gesture");
        }
      }
    }
  }
  for (double gap : {-0.01, 0.0, 0.5}) {
    Pointer pointer;
    ui::WaylandWindow page;
    pointer.Over(&page);
    pointer.Fingers(-20);
    pointer.source.now.seconds = 1 + gap;
    pointer.Fingers(2);
    pointer.Lift();
    Expect(Total(page, EventType::kScrollFlingStart) == 0, "a stale or invalid interval produced momentum");
  }
  {
    Pointer pointer;
    ui::WaylandWindow page;
    pointer.Over(&page);
    pointer.Fingers(-20);
    pointer.Wheel(-1);
    pointer.Fingers(1);
    pointer.Lift();
    Expect(Total(page, EventType::kScrollFlingStart) == 0, "a wheel step joined two separate gestures");
  }
  for (double delivery_gap : {0.0, 0.0001, 0.01, 0.25}) {
    Pointer pointer;
    ui::WaylandWindow page;
    pointer.Over(&page);
    pointer.source.now.seconds += 1;
    for (int step = 0; step < 3; ++step) {
      pointer.source.OnPointerAxisSourceEvent(WL_POINTER_AXIS_SOURCE_FINGER);
      pointer.source.OnPointerAxisEvent({5, -10}, base::TimeTicks{1 + step * 0.01}, false);
      pointer.source.now.seconds += delivery_gap;
      pointer.source.OnPointerFrameEvent();
    }
    pointer.source.OnPointerAxisStopEvent(WL_POINTER_AXIS_VERTICAL_SCROLL, {1.03});
    pointer.Frame();
    const auto& fling = page.heard.back();
    Expect(fling.type == EventType::kScrollFlingStart && std::abs(fling.x - 500) < 1 &&
               std::abs(fling.y + 1000) < 1,
           "dispatch timing changed the velocity of the same touchpad gesture");
  }
  std::cout << "ok\n";
}
