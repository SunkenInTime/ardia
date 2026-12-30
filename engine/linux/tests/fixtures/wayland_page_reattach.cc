#include <cassert>
#include <cstdio>
#include <initializer_list>
#include <optional>
#include <vector>

struct wl_surface {};
struct xdg_surface {};
struct xdg_toplevel {};

namespace gfx {
struct Vector2d {
  int x = 0;
  int y = 0;
  bool operator==(const Vector2d&) const = default;
};
struct Size {
  int width;
  int height;
  bool operator==(const Size&) const = default;
};
struct Rect {
  Size size;
};
}

struct WaylandFrameManager {
  struct Frame {
    std::optional<int> wl_frame_callback;
  } frame;
  struct Timer {
    bool stopped = false;
    void Stop() { stopped = true; }
  } frame_callback_timer_;
  struct Source {
    bool ready = false;
    void OnFrameCallbackUnavailable() { ready = true; }
  } source;
  Source* begin_frame_source_ = nullptr;
  std::vector<Frame*> submitted_frames_;
  bool resumed = false;
  void MaybeProcessPendingFrame() {
    assert(!frame.wl_frame_callback && frame_callback_timer_.stopped);
    resumed = true;
  }
  void OnSubsurfaceReparented();
};

#include "reparent.inc"

struct WaylandHostedWindow {
  WaylandFrameManager frames;
  WaylandFrameManager* frame_manager() { return &frames; }
  wl_surface* host_surface_ = nullptr;
  xdg_surface* host_xdg_surface_ = nullptr;
  xdg_toplevel* host_toplevel_ = nullptr;
  gfx::Vector2d offset_in_host_;
  bool visible_ = false;
  bool pending_activation_ = false;
  int redraws = 0;
  wl_surface* damaged_host = nullptr;
  gfx::Size size_px{1280, 720};

  void AttachToHost(wl_surface*, xdg_surface*, xdg_toplevel*, const gfx::Vector2d&);
  void DetachFromHost();
  void SetHostedKeyboardFocus(bool) {}
  void HideChildPopups() {}
  WaylandHostedWindow* delegate() { return this; }
  const WaylandHostedWindow& latched_state() const { return *this; }
  void OnDamageRect(gfx::Rect damage) {
    assert(damage.size == size_px);
    damaged_host = host_surface_;
    ++redraws;
  }
};

#include "attach.inc"
#include "detach.inc"

enum class Submission { None, Acknowledged, Waiting };

void CheckMove(bool visible, bool detach, bool same_host, Submission submission,
               bool external_source) {
  wl_surface a, b;
  wl_surface* destination = same_host ? &a : &b;
  xdg_surface shell;
  xdg_toplevel top;
  WaylandHostedWindow page;
  page.AttachToHost(&a, &shell, &top, {});
  assert(page.redraws == 0);
  page.visible_ = visible;
  auto& frames = page.frames;
  if (submission != Submission::None) {
    frames.submitted_frames_.push_back(&frames.frame);
  }
  const bool waiting = submission == Submission::Waiting;
  if (waiting) {
    frames.frame.wl_frame_callback = 1;
  }
  if (external_source) {
    frames.begin_frame_source_ = &frames.source;
  }
  if (detach) {
    page.DetachFromHost();
  }
  page.AttachToHost(destination, &shell, &top, {});
  const bool redraw = visible && (detach || !same_host);
  assert(page.redraws == int(redraw));
  assert(page.damaged_host == (redraw ? destination : nullptr));
  assert(frames.resumed == (waiting && redraw));
  assert(frames.frame_callback_timer_.stopped == (waiting && redraw));
  assert(frames.source.ready == (external_source && waiting && redraw));
  assert(frames.frame.wl_frame_callback.has_value() == (waiting && !redraw));
  if (waiting) {
    frames.frame.wl_frame_callback = 2;
  }
  page.AttachToHost(destination, &shell, &top, {17, 26});
  assert(!waiting || frames.frame.wl_frame_callback == 2);
  assert(page.redraws == int(redraw));
  assert((page.offset_in_host_ == gfx::Vector2d{17, 26}));
  assert(page.visible_ == visible);
}

int main() {
  for (auto submission : {Submission::None, Submission::Acknowledged, Submission::Waiting}) {
    for (bool visible : {true, false}) {
      for (bool detach : {false, true}) {
        for (bool same_host : {false, true}) {
          for (bool external_source : {true, false}) {
            CheckMove(visible, detach, same_host, submission, external_source);
          }
        }
      }
    }
  }
  std::puts("ok");
}
