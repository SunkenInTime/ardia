#include <algorithm>
#include <cassert>
#include <cstdint>
#include <functional>
#include <iostream>
#include <memory>
#include <optional>
#include <utility>
#include <vector>

#define FROM_HERE 0

namespace gfx {
struct Size {
  int w = 0, h = 0;
  int width() const { return w; }
  int height() const { return h; }
  bool IsEmpty() const { return w <= 0 || h <= 0; }
  bool operator==(const Size&) const = default;
};
struct SizeF {
  float w = 0, h = 0;
  SizeF() = default;
  SizeF(float width, float height) : w(width), h(height) {}
  explicit SizeF(const Size& size) : w(size.w), h(size.h) {}
  float width() const { return w; }
  float height() const { return h; }
  bool IsEmpty() const { return w <= 0 || h <= 0; }
};
struct Rect {
  int l = 0, t = 0, w = 0, h = 0;
  Rect() = default;
  Rect(int x, int y, int width, int height) : l(x), t(y), w(width), h(height) {}
  explicit Rect(const Size& size) : w(size.w), h(size.h) {}
  int x() const { return l; }
  int y() const { return t; }
  int width() const { return w; }
  int height() const { return h; }
  bool IsEmpty() const { return w <= 0 || h <= 0; }
  Size size() const { return {w, h}; }
  void Intersect(const Rect& other) {
    const int right = std::min(l + w, other.l + other.w);
    const int bottom = std::min(t + h, other.t + other.h);
    l = std::max(l, other.l);
    t = std::max(t, other.t);
    w = std::max(0, right - l);
    h = std::max(0, bottom - t);
  }
  bool operator==(const Rect&) const = default;
};
struct RectF {
  float l = 0, t = 0, w = 0, h = 0;
  RectF() = default;
  RectF(float x, float y, float width, float height)
      : l(x), t(y), w(width), h(height) {}
  float x() const { return l; }
  float y() const { return t; }
  float width() const { return w; }
  float height() const { return h; }
  bool IsEmpty() const { return w <= 0 || h <= 0; }
};
}

namespace base {
template <typename T>
struct WeakPtr {
  T* value;
  T* operator->() const { return value; }
  explicit operator bool() const { return value; }
};
template <typename T>
struct AutoReset {
  AutoReset(T* slot, T now) : slot_(slot), before_(std::exchange(*slot, now)) {}
  ~AutoReset() { *slot_ = before_; }
  T* slot_;
  T before_;
};
std::vector<std::function<void()>> tasks;
struct SequencedTaskRunner {
  static SequencedTaskRunner* GetCurrentDefault() {
    static SequencedTaskRunner runner;
    return &runner;
  }
  void PostTask(int, std::function<void()> task) {
    tasks.push_back(std::move(task));
  }
};
template <typename F, typename... A>
std::function<void()> BindOnce(F function, A... args) {
  return [=] { function(args...); };
}
void RunTasks() {
  for (auto& task : std::exchange(tasks, {})) {
    task();
  }
}
}

struct Shown {
  gfx::Size page;
  gfx::RectF source{0, 0, 1, 1};
};

class WaylandHostedWindow;

class WaylandSurface {
 public:
  explicit WaylandSurface(WaylandHostedWindow* window) : window_(window) {}
  int surface() const { return 7; }
  bool viewport() const { return has_viewport; }
  void Commit(bool) {
    ++commits;
    shown = pending;
  }
  bool has_buffer() const { return state_.buffer_id; }
  std::optional<bool> ApplyPendingState();
PATCHED_REAPPLY_CROP

  bool has_viewport = true;
  bool apply_state_immediately_ = false;
  struct Buffer {
    uint32_t buffer_id = 0;
    bool buffer = false;
    gfx::Size size_px;
  };
  Buffer pending_state_, state_;
  int commits = 0;
  Shown pending, shown;

 private:
  WaylandHostedWindow* window_;
};

struct State {
  gfx::Rect bounds_dip;
  gfx::Size size_px;
};

class WaylandHostedWindow {
 public:
  WaylandSurface* root_surface() { return &surface; }
  const State& latched_state() const { return latched; }
  const State& GetLatestRequestedState() const { return requested; }
  base::WeakPtr<WaylandHostedWindow> AsHostedWeakPtr() { return {this}; }
  void ShowAtSizeNow(const gfx::Size& size_dip);
  void CropShownBuffer();
  void ExpectCommit(uint64_t seq);
  void NoteCommitted(uint64_t seq);
  void ClipRootSurface(const gfx::Size& buffer_size_px,
                       gfx::RectF& crop,
                       gfx::SizeF& viewport_px);

  void Place(int width, int height, uint64_t seq, bool shown_now) {
    requested = At(width, height);
    if (shown_now) {
      ShowAtSizeNow({width, height});
    }
    ExpectCommit(seq);
  }
  void Draw(int width, int height) {
    latched = At(width, height);
    surface.pending_state_ = {++last_buffer_id, true, latched.size_px};
    surface.ApplyPendingState();
    surface.Commit(true);
  }
  void FreeDrawnBuffer() {
    surface.pending_state_.buffer = surface.state_.buffer = false;
  }
  State At(int width, int height) const {
    return {gfx::Rect(0, 0, width, height),
            gfx::Size{width * scale, height * scale}};
  }

  int scale = 1;
  uint32_t last_buffer_id = 0;
  State latched, requested;
  WaylandSurface surface{this};
  bool visible_ = true;
  gfx::Rect clip_dip_;
  uint64_t expected_commit_seq_ = 0;
  gfx::Size expected_commit_size_px_;
  gfx::Size applied_size_px_;
  gfx::Size applied_size_dip_;
  gfx::Rect applied_clip_dip_;
  gfx::Size shown_size_dip_;
  bool cropping_shown_buffer_ = false;
};

WaylandHostedWindow* g_window = nullptr;
std::vector<std::pair<uint64_t, gfx::Size>> committed;

void NotePageCommitted(int, uint64_t seq) {
  committed.emplace_back(seq, g_window->surface.shown.page);
}
void (*g_ardia_wayland_hosted_page_committed)(int, uint64_t) =
    &NotePageCommitted;

PATCHED_FUNCTIONS

std::optional<bool> WaylandSurface::ApplyPendingState() {
  gfx::RectF crop;
  gfx::SizeF viewport_px;
  assert(pending_state_.buffer_id && "there is something to cut");
  assert((pending_state_.buffer || pending_state_.buffer_id == state_.buffer_id) &&
         "a freed buffer is never attached again");
  state_ = pending_state_;
  const Shown before = pending;
  window_->ClipRootSurface(state_.size_px, crop, viewport_px);
  assert(has_viewport || crop.IsEmpty());
  const gfx::SizeF size =
      viewport_px.IsEmpty() ? gfx::SizeF(state_.size_px) : viewport_px;
  const gfx::RectF source = crop.IsEmpty() ? gfx::RectF(0, 0, 1, 1) : crop;
  assert(source.x() >= 0 && source.x() + source.width() <= 1.0001f);
  assert(source.y() >= 0 && source.y() + source.height() <= 1.0001f);
  const auto near = [](float a, float b) { return std::abs(a - b) < 0.01f; };
  assert(near(source.width() * state_.size_px.w, size.w) &&
         near(source.height() * state_.size_px.h, size.h) &&
         "a page is cut, never stretched");
  pending = {{static_cast<int>(size.w / window_->scale + 0.5f),
              static_cast<int>(size.h / window_->scale + 0.5f)},
             source};
  return !(pending.page == before.page);
}

void Expect(const WaylandHostedWindow& window, int width, int height) {
  const gfx::Size page = window.surface.shown.page;
  if (page != gfx::Size{width, height}) {
    std::cout << "shows " << page.w << "x" << page.h << " instead of " << width
              << "x" << height << "\n";
    std::exit(1);
  }
}

void AWindowThatShrinksAndGrows(int scale) {
  WaylandHostedWindow window;
  g_window = &window;
  window.scale = scale;
  window.Place(1000, 800, 1, true);
  Expect(window, 0, 0);
  assert(window.surface.commits == 0 && "a page without a buffer sends nothing");
  window.Draw(1000, 800);
  Expect(window, 1000, 800);
  window.Place(900, 700, 2, true);
  Expect(window, 900, 700);
  window.Place(700, 750, 3, true);
  Expect(window, 700, 750);
  window.Draw(1000, 800);
  Expect(window, 700, 750);
  window.Draw(900, 700);
  Expect(window, 700, 700);
  window.Place(950, 780, 4, true);
  Expect(window, 900, 700);
  const int commits = window.surface.commits;
  window.Place(960, 790, 5, true);
  assert(window.surface.commits == commits && "nothing to cut, nothing to send");
  window.Draw(960, 790);
  Expect(window, 960, 790);
  base::RunTasks();
}

void AHeldSizeIsShownOnlyWithItsBuffer() {
  WaylandHostedWindow window;
  g_window = &window;
  window.Place(1000, 800, 1, true);
  window.Draw(1000, 800);
  window.Place(600, 800, 2, false);
  Expect(window, 1000, 800);
  window.Draw(1000, 800);
  Expect(window, 1000, 800);
  committed.clear();
  window.Draw(600, 800);
  Expect(window, 600, 800);
  assert(committed.size() == 1 && committed[0].first == 2);
  assert(committed[0].second == (gfx::Size{1000, 800}) &&
         "the app hears of the size before the page shows it");
}

void AHeldBiggerSizeIsShownWhole() {
  WaylandHostedWindow window;
  g_window = &window;
  window.Place(700, 800, 1, true);
  window.Draw(700, 800);
  window.Place(1000, 800, 2, false);
  Expect(window, 700, 800);
  window.Draw(1000, 800);
  Expect(window, 1000, 800);
}

void TheCutGoesByTheBufferNotByAStateThatHasNoneYet() {
  WaylandHostedWindow window;
  g_window = &window;
  window.Draw(1000, 800);
  window.latched = window.At(500, 400);
  window.Place(900, 700, 1, true);
  Expect(window, 900, 700);
}

void AHeldSizeTheBufferAlreadyHasIsShownOnlyOnceTheAppKnows() {
  WaylandHostedWindow window;
  g_window = &window;
  window.Place(1000, 800, 1, true);
  window.Draw(1000, 800);
  window.Place(700, 800, 2, true);
  Expect(window, 700, 800);
  committed.clear();
  window.Place(1000, 800, 3, false);
  Expect(window, 700, 800);
  base::RunTasks();
  assert(committed.size() == 1 && committed[0].first == 3);
  assert(committed[0].second == (gfx::Size{700, 800}));
  Expect(window, 1000, 800);
}

void AClipAndASizeCutTogether() {
  WaylandHostedWindow window;
  g_window = &window;
  window.Draw(1000, 800);
  window.clip_dip_ = gfx::Rect(100, 0, 900, 800);
  window.Place(1000, 800, 1, true);
  Expect(window, 900, 800);
  assert(window.applied_clip_dip_.x() == 100);
  window.Place(600, 800, 2, true);
  Expect(window, 500, 800);
  assert(window.surface.shown.source.x() > 0.099f &&
         window.surface.shown.source.x() < 0.101f);
}

void APageIsCutAfterChromiumFreedItsBuffer() {
  WaylandHostedWindow window;
  g_window = &window;
  window.Draw(1000, 800);
  window.FreeDrawnBuffer();
  window.Place(900, 700, 1, true);
  Expect(window, 900, 700);
  window.Place(700, 600, 2, true);
  Expect(window, 700, 600);
}

void APageWhoseNewBufferWasRefusedIsLeftAlone() {
  WaylandHostedWindow window;
  g_window = &window;
  window.Draw(1000, 800);
  window.surface.pending_state_.buffer_id = 0;
  window.surface.pending_state_.buffer = false;
  const int commits = window.surface.commits;
  window.Place(900, 700, 1, true);
  assert(window.surface.commits == commits && "the page would vanish");
  window.Draw(1000, 800);
  Expect(window, 900, 700);
}

void WithoutAViewportNothingIsCut() {
  WaylandHostedWindow window;
  g_window = &window;
  window.surface.has_viewport = false;
  window.Draw(1000, 800);
  window.Place(600, 800, 1, true);
  window.Draw(1000, 800);
  Expect(window, 1000, 800);
}

int main() {
  AWindowThatShrinksAndGrows(1);
  AWindowThatShrinksAndGrows(2);
  AHeldSizeIsShownOnlyWithItsBuffer();
  AHeldBiggerSizeIsShownWhole();
  TheCutGoesByTheBufferNotByAStateThatHasNoneYet();
  AHeldSizeTheBufferAlreadyHasIsShownOnlyOnceTheAppKnows();
  AClipAndASizeCutTogether();
  APageIsCutAfterChromiumFreedItsBuffer();
  APageWhoseNewBufferWasRefusedIsLeftAlone();
  WithoutAViewportNothingIsCut();
  std::cout << "ok\n";
}
