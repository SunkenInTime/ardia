#include <cassert>
#include <cstdint>
#include <iostream>
#include <memory>
#include <optional>
#include <vector>

namespace wl {
enum class EventDispatchPolicy { kImmediate };
}
namespace gfx {
struct Vector2dF {
  float x = 0;
  float y = 0;
  bool operator==(const Vector2dF&) const = default;
};
struct PointF {
  float left = 0;
  float top = 0;
  float x() const { return left; }
  float y() const { return top; }
  Vector2dF operator-(PointF other) const { return {left - other.left, top - other.top}; }
  bool operator==(const PointF&) const = default;
};
}
namespace base {
template <class T>
using WeakPtr = std::shared_ptr<T>;
}

using EventFlags = int;
enum { EF_LEFT_MOUSE_BUTTON = 1, EF_MIDDLE_MOUSE_BUTTON = 2, EF_RIGHT_MOUSE_BUTTON = 4,
       EF_BACK_MOUSE_BUTTON = 8, EF_FORWARD_MOUSE_BUTTON = 16 };
int EventTimeForNow() { return 1; }

struct WaylandWindow : std::enable_shared_from_this<WaylandWindow> {
  int host = 1;
  WaylandWindow* AsWaylandHostedWindow() { return this; }
  int host_surface() { return host; }
  WaylandWindow* root_surface() { return this; }
  WaylandWindow* surface() { return this; }
  auto AsWeakPtr() { return shared_from_this(); }
};

struct WaylandPointer {
  WaylandPointer* connection_ = this;
  WaylandPointer* delegate_ = this;
  std::shared_ptr<WaylandWindow> entered_page_ = std::make_shared<WaylandWindow>();
  std::shared_ptr<WaylandWindow> entered_surface_ = entered_page_;
  std::shared_ptr<WaylandWindow> peek = std::make_shared<WaylandWindow>();
  WaylandWindow* current = entered_page_.get();
  gfx::PointF entered_location_{770.25f, 451.5f};
  gfx::PointF location = entered_location_;
  gfx::Vector2dF page_offset_;
  base::WeakPtr<WaylandWindow> routed_page_ = entered_page_;
  bool dragging = false;
  std::optional<uint32_t> press_serial_;
  int buttons = 0;
  int changes = 0;
  bool IsDragInProgress() const { return dragging; }
  bool IsPointerButtonPressed(EventFlags mask) const { return mask & buttons; }
  WaylandPointer* window_manager() { return this; }
  WaylandWindow* GetCurrentPointerFocusedWindow() { return current; }
  auto GetAllWindows() { return std::vector{entered_page_.get(), peek.get()}; }
  gfx::PointF GetPointerLocation() const { return location; }
  void OnPointerFocusChanged(WaylandWindow* target, gfx::PointF at, int, wl::EventDispatchPolicy) {
    ++changes;
    current = target;
    location = at;
  }
  void OnPointerMotionEvent(gfx::PointF at, int, wl::EventDispatchPolicy, bool) { location = at; }
  bool HasPressedButton() const;
  bool RoutedPress(const WaylandWindow& origin, uint32_t serial) const;
  void RefreshHostedPointer();
};

uint64_t (*g_ardia_wayland_pointer_target)(uint64_t, float*, float*) = nullptr;
uint64_t hit = 0;
uint64_t Resolve(uint64_t source, float* x, float* y) {
  assert(*x == 770.25f && *y == 451.5f);
  if (hit && hit != source) {
    *x -= 80;
    *y -= 60;
  }
  return hit;
}

#include "pointer_target.inc"

int main() {
  g_ardia_wayland_pointer_target = Resolve;
  for (int buttons = 0; buttons < 32; ++buttons) {
    for (bool dragging : {false, true}) {
      WaylandPointer p;
      p.buttons = buttons;
      p.dragging = dragging;
      hit = reinterpret_cast<uintptr_t>(p.peek.get());
      p.RefreshHostedPointer();
      if (buttons || dragging) {
        assert(p.current == p.entered_page_.get() && p.changes == 0);
        continue;
      }
      assert(p.current == p.peek.get() && p.location == gfx::PointF(690.25f, 391.5f));
      p.buttons = EF_LEFT_MOUSE_BUTTON;
      assert(!p.RoutedPress(*p.peek, 0));
      p.press_serial_ = 42;
      assert(p.RoutedPress(*p.peek, 42));
      assert(!p.RoutedPress(*p.peek, 43));
      assert(!p.RoutedPress(*p.entered_page_, 42));
      assert(!p.RoutedPress(WaylandWindow(), 42));
      p.buttons = 0;
      assert(!p.RoutedPress(*p.peek, 42));
      p.RefreshHostedPointer();
      assert(p.changes == 2 && p.current == p.peek.get());
      p.current = p.entered_page_.get();
      p.RefreshHostedPointer();
      assert(p.current == p.entered_page_.get() && p.changes == 2);
      p.current = p.peek.get();
      hit = reinterpret_cast<uintptr_t>(p.entered_page_.get());
      p.RefreshHostedPointer();
      assert(p.current == p.entered_page_.get() && p.location == p.entered_location_);
      p.peek->host = 2;
      hit = reinterpret_cast<uintptr_t>(p.peek.get());
      p.RefreshHostedPointer();
      assert(!p.current);
      hit = 0;
      p.RefreshHostedPointer();
      assert(!p.current);
    }
  }
  std::cout << "ok\n";
}
