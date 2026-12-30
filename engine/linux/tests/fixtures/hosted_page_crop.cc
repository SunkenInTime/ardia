#include <algorithm>
#include <cassert>
#include <cmath>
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
  void Scale(float x, float y) { w *= x; h *= y; }
  bool operator==(const SizeF&) const = default;
};
SizeF ScaleSize(const SizeF& size, float x, float y) { return {size.w * x, size.h * y}; }
Size ToRoundedSize(const SizeF& size) {
  return {static_cast<int>(std::lround(size.w)), static_cast<int>(std::lround(size.h))};
}
SizeF ScaleSize(const SizeF& size, float by) { return {size.w * by, size.h * by}; }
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
  SizeF size() const { return {w, h}; }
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
    gfx::SizeF stretched_px{};
    gfx::RectF part{};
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
void CheckCut(const gfx::RectF& cut, const gfx::SizeF& buffer);

void NotePageCommitted(int, uint64_t seq) {
  committed.emplace_back(seq, g_window->surface.shown.page);
}
void (*g_ardia_wayland_hosted_page_committed)(int, uint64_t) =
    &NotePageCommitted;

PATCHED_FUNCTIONS

void CheckCut(const gfx::RectF& cut, const gfx::SizeF& buffer) {
  const auto whole = [](float value) { return value == std::floor(value); };
  assert(whole(cut.width()) && whole(cut.height()) && cut.width() >= 1 && cut.height() >= 1 &&
         "an unscaled cut with a fractional size ends the connection");
  assert(whole(cut.x()) && whole(cut.y()) && "whole units stay sharp");
  assert(cut.x() >= 0 && cut.y() >= 0 && cut.x() + cut.width() <= buffer.width() &&
         cut.y() + cut.height() <= buffer.height() && "a cut past the buffer ends the connection");
}

std::optional<bool> WaylandSurface::ApplyPendingState() {
  gfx::RectF crop = pending_state_.part;
  gfx::SizeF viewport_px = pending_state_.stretched_px;
  assert(pending_state_.buffer_id && "there is something to cut");
  assert((pending_state_.buffer || pending_state_.buffer_id == state_.buffer_id) &&
         "a freed buffer is never attached again");
  state_ = pending_state_;
  const Shown before = pending;
  window_->ClipRootSurface(state_.size_px, crop, viewport_px);
  assert(has_viewport || crop.IsEmpty());
  const gfx::RectF source = crop.IsEmpty() ? gfx::RectF(0, 0, 1, 1) : crop;
  const gfx::SizeF size = viewport_px.IsEmpty() ? gfx::SizeF(state_.size_px.w * source.width(),
                                                             state_.size_px.h * source.height())
                                                : viewport_px;
  assert(source.x() >= 0 && source.x() + source.width() <= 1.0001f);
  assert(source.y() >= 0 && source.y() + source.height() <= 1.0001f);
  const auto near = [](float a, float b) { return std::abs(a - b) < 0.01f; };
  const gfx::SizeF whole = state_.stretched_px.IsEmpty() || !state_.part.IsEmpty() ? gfx::SizeF(state_.size_px) : state_.stretched_px;
  assert(near(source.width() * whole.w, size.w) && near(source.height() * whole.h, size.h) &&
         "a page is cut, never stretched");
  gfx::SizeF seen(size.w / window_->scale, size.h / window_->scale);
  if (!crop.IsEmpty()) {
    gfx::RectF sent(source.x() * state_.size_px.w, source.y() * state_.size_px.h,
                    source.width() * state_.size_px.w, source.height() * state_.size_px.h);
    if (CutToWholeUnits(size, sent)) {
      seen = {sent.width() / window_->scale, sent.height() / window_->scale};
      CheckCut(sent, {static_cast<float>(state_.size_px.w), static_cast<float>(state_.size_px.h)});
    }
  }
  pending = {{static_cast<int>(seen.w + 0.5f), static_cast<int>(seen.h + 0.5f)}, source};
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

using wl_fixed_t = int32_t;
wl_fixed_t wl_fixed_from_int(int value) { return value * 256; }
wl_fixed_t wl_fixed_from_double(double value) {
  return static_cast<wl_fixed_t>(std::lround(value * 256));
}

namespace base {
int ClampRound(float value) { return static_cast<int>(std::lround(value)); }
}

std::pair<int, int> Destination(const gfx::SizeF& viewport_dst_dip) {
  const float dst_to_set[2] = {viewport_dst_dip.width(), viewport_dst_dip.height()};
  return {PATCHED_DESTINATION};
}

struct Request {
  wl_fixed_t source[4];
  float destination[2] = {-1, -1};
};

struct SurfaceState {
  float scale;
};
float GetWaylandScale(const SurfaceState& state) { return state.scale; }

Request Ask(const gfx::SizeF& buffer_px, const gfx::RectF& crop, gfx::SizeF viewport_px,
            const SurfaceState& pending_state_) {
  const gfx::SizeF bounds =
      viewport_px.IsEmpty() ? ScaleSize(buffer_px, 1.f / GetWaylandScale(pending_state_)) : buffer_px;
  gfx::RectF viewport_src_dip(crop.x() * bounds.width(), crop.y() * bounds.height(),
                              crop.width() * bounds.width(), crop.height() * bounds.height());
  Request request;
  wl_fixed_t* src_to_set = request.source;
  src_to_set[0] = wl_fixed_from_double(viewport_src_dip.x());
  src_to_set[1] = wl_fixed_from_double(viewport_src_dip.y());
  src_to_set[2] = wl_fixed_from_double(viewport_src_dip.width());
  src_to_set[3] = wl_fixed_from_double(viewport_src_dip.height());
PATCHED_REQUEST
  const gfx::SizeF shown = viewport_px.IsEmpty()
                               ? viewport_src_dip.size()
                               : gfx::ScaleSize(viewport_px, 1.f / GetWaylandScale(pending_state_));
  if (shown != viewport_src_dip.size()) {
    request.destination[0] = shown.width();
    request.destination[1] = shown.height();
  }
  return request;
}

void EveryRequestForACutIsOneWaylandAccepts() {
  int unscaled = 0, scaled = 0;
  for (float scale : {1.f, 1.25f, 1.5f, 1.75f, 2.f, 3.f}) {
    for (const auto& [sized, inexact] : {std::pair{true, false}, {true, true}, {false, false}}) {
      for (float width = 1; width <= 701; width += 3.078125f) {
        const gfx::SizeF buffer(701 * scale, 841 * scale);
        const gfx::RectF crop((701 - width) / 701, 0, width / 701, 700.5f / 841);
        const gfx::SizeF cut = inexact ? gfx::SizeF(width * scale, 700.5f * scale)
                                       : gfx::SizeF(buffer.width() * crop.width(), buffer.height() * crop.height());
        const Request request = Ask(buffer, crop, sized ? cut : gfx::SizeF(), {scale});
        const float sent_width = request.source[2] / 256.f, sent_height = request.source[3] / 256.f;
        const float units = sized ? scale : 1.f;
        if (request.destination[0] < 0) {
          ++unscaled;
          assert(request.destination[1] < 0 && "both sides of the destination are unset together");
          for (wl_fixed_t side : request.source) {
            assert(side % 256 == 0 && side >= 0 && "without a destination only whole units are accepted");
          }
          assert(units == 1 && "a cut in buffer pixels needs a destination on a scaled screen");
          assert(sent_width >= 1 && sent_width <= width + 0.02f && width - sent_width < 1 &&
                 700.5f - sent_height < 1 && "at most one unit is lost");
        } else {
          ++scaled;
          assert(units != 1 && "a page that isn't scaled needs no destination");
          assert(std::abs(request.destination[0] - width) < 0.01f &&
                 std::abs(request.destination[1] - 700.5f) < 0.01f && "the page shows at its own size");
          assert(std::abs(sent_width - cut.width()) < 0.01f &&
                 std::abs(sent_height - cut.height()) < 0.01f && "a scaled cut stays exact");
        }
        assert(request.source[0] + request.source[2] <=
                   wl_fixed_from_double(buffer.width() / (sized ? 1.f : scale)) + 1 &&
               "a cut past the buffer is refused");
      }
    }
  }
  assert(unscaled > 1000 && scaled > 1000);
}

void APlainColorStretchedOverThePageIsCutLikeAPage() {
  for (int side : {1, 4}) {
    WaylandHostedWindow window;
    g_window = &window;
    window.latched = window.At(346, 419);
    window.surface.pending_state_ = {++window.last_buffer_id, true, {side, side}, {346, 419}};
    window.surface.ApplyPendingState();
    window.surface.Commit(true);
    Expect(window, 346, 419);
    window.Place(346, 3, 1, true);
    Expect(window, 346, 3);
  }
}

void APartOfALargerBufferIsCutByWhatItShows() {
  for (const gfx::SizeF size : {gfx::SizeF(488, 394), gfx::SizeF()}) {
    for (int height : {394, 115}) {
      for (int shown : {1, 3, 100}) {
        WaylandHostedWindow window;
        g_window = &window;
        window.latched = window.At(488, height);
        window.surface.pending_state_ = {++window.last_buffer_id, true, {701, 841},
                                         size.IsEmpty() ? size : gfx::SizeF(488, height),
                                         {0, 0, 488 / 701.f, height / 841.f}};
        window.surface.ApplyPendingState();
        window.surface.Commit(true);
        window.Place(488, shown, 1, true);
        Expect(window, 488, shown);
      }
    }
  }
}

void ADestinationNeverHasASideOfZero() {
  for (float side = 0.01f; side < 3; side += 0.01f) {
    const auto [width, height] = Destination({side, 700});
    const auto [wide, low] = Destination({700, side});
    assert(width >= 1 && height == 700 && wide == 700 && low >= 1 && width - side < 1);
  }
  assert((Destination({488.1328125f, 0.46875f}) == std::pair{488, 1}));
  assert((Destination({479.8828125f, 0.13671875f}) == std::pair{480, 1}));
}

void APageThatStillShowsItsOldBufferAfterItsSizeChanged() {
  for (int before = 690; before <= 710; ++before) {
    for (int after : {346, 347, 350, 351, 500}) {
      WaylandHostedWindow window;
      g_window = &window;
      window.Place(before, 861, 1, true);
      window.Draw(before, 861);
      window.latched = window.At(after, 859);
      window.Place(after, 859, 2, true);
      window.surface.ApplyPendingState();
      window.surface.Commit(false);
      Expect(window, after, 859);
      window.Place(after - 45, 700, 3, true);
      Expect(window, after - 45, 700);
      window.Draw(after - 45, 700);
      Expect(window, after - 45, 700);
    }
  }
}

void APaneThatOpensOverAPageDrawnForItsOldSize() {
  WaylandHostedWindow window;
  g_window = &window;
  window.Place(701, 841, 1, true);
  window.Draw(701, 841);
  window.Place(3, 841, 2, true);
  Expect(window, 3, 841);
  window.latched = window.At(346, 841);
  window.surface.pending_state_ = {++window.last_buffer_id, true, {701, 841}};
  window.surface.ApplyPendingState();
  window.surface.Commit(true);
  Expect(window, 3, 841);
}

void AnUnscaledCutIsAlwaysWholeAndInsideTheBuffer() {
  for (int step = 100; step <= 300; step += 5) {
    const float scale = step / 100.f;
    for (int dip = 1; dip <= 900; dip += 7) {
      const float bounds = std::ceil(900 * scale);
      const float at = (900 - dip) * scale, size = dip * scale;
      gfx::RectF cut(at, at / 2, size, size);
      assert(CutToWholeUnits({size, size}, cut));
      CheckCut(cut, {bounds, bounds});
      assert(cut.width() <= size + 0.02f && cut.width() > size - 1.f && "at most one unit is lost");
      gfx::RectF scaled(at, at / 2, size, size);
      assert(!CutToWholeUnits({size + 1, size}, scaled) && scaled.width() == size &&
             "a page that is scaled keeps its exact cut");
    }
  }
  gfx::RectF inexact(0, 0, 345.99997f, 346.00003f);
  assert(CutToWholeUnits({345.99997f, 346.00003f}, inexact));
  assert(inexact.width() == 346 && inexact.height() == 346);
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
  APageThatStillShowsItsOldBufferAfterItsSizeChanged();
  APaneThatOpensOverAPageDrawnForItsOldSize();
  AnUnscaledCutIsAlwaysWholeAndInsideTheBuffer();
  EveryRequestForACutIsOneWaylandAccepts();
  APlainColorStretchedOverThePageIsCutLikeAPage();
  APartOfALargerBufferIsCutByWhatItShows();
  ADestinationNeverHasASideOfZero();
  std::cout << "ok\n";
}
