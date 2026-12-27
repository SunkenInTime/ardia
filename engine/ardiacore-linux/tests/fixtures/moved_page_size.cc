#include <cstdint>
#include <cstdlib>
#include <iostream>
#include <optional>
#include <string>
#include <utility>
#include <vector>

#define BUILDFLAG(flag) 1

namespace gfx {
using AcceleratedWidget = int;
constexpr AcceleratedWidget kNullAcceleratedWidget = 0;
struct Size {
  int w = 0, h = 0;
  bool operator==(const Size&) const = default;
};
struct Rect {
  int l = 0, t = 0, w = 0, h = 0;
  int x() const { return l; }
  int y() const { return t; }
  Size size() const { return {w, h}; }
  bool operator==(const Rect&) const = default;
};
struct RoundedCornersF {};
}

struct PagePlacement {
  int x, y, width, height, clip_x, clip_y, clip_width, clip_height;
};
std::pair<int, int> PopupAnchorOffset(const PagePlacement& placement) {
  return {placement.x, placement.y};
}

struct WaylandHostWindow {
  void* surface = nullptr;
  void* shell_surface = nullptr;
  void* toplevel = nullptr;
};

struct Page {
  void* host = nullptr;
  bool visible = false;
  gfx::Size size;
  gfx::Rect clip;
  uint64_t expected = 0;
  int offset_x = 0;
  int sizes_sent = 0;
  bool operator==(const Page&) const = default;
};
Page page;

int surfaces[3];
std::optional<WaylandHostWindow> WaylandHostOf(uint64_t window) {
  return WaylandHostWindow{&surfaces[window], &surfaces[window], nullptr};
}

namespace ui {
struct BaseWindow {
  bool IsVisible() const { return page.visible; }
};
void* ArdiaWaylandHostedHostSurface(gfx::AcceleratedWidget) { return page.host; }
bool ArdiaWaylandHostedAttach(gfx::AcceleratedWidget, void* surface, void*, void*,
                              int offset_x, int) {
  page.host = surface;
  page.offset_x = offset_x;
  return true;
}
void ArdiaWaylandHostedSetGeometry(gfx::AcceleratedWidget, const gfx::Size& size,
                                   const gfx::Rect& clip, bool) {
  page.size = size;
  page.clip = clip;
  ++page.sizes_sent;
}
void ArdiaWaylandHostedExpectCommit(gfx::AcceleratedWidget, uint64_t seq) {
  page.expected = seq;
}
}

struct Browser {
  ui::BaseWindow window;
  ui::BaseWindow* GetWindow() { return &window; }
};
using BrowserWindowInterface = Browser;
gfx::AcceleratedWidget WidgetOf(Browser*) { return 1; }
void ResizeWithPageContent(Browser*) {}
bool WaylandPageAttachedTo(Browser*, uint64_t window) {
  return page.host == &surfaces[window];
}
namespace linux_app {
void RoundWaylandPage(Browser*, gfx::RoundedCornersF, gfx::Size, gfx::Rect) {}
}

struct HostedBrowser {
  uint64_t placement_window = 0;
  std::optional<PagePlacement> placement;
  gfx::RoundedCornersF corners;
  uint64_t placement_seq = 0;
  bool placement_shown_now = false;
};
int args = 0;
gfx::RoundedCornersF PageCornersArg(int, const PagePlacement&) { return {}; }
std::string OkDict() { return ""; }
std::string ErrorDict(const char* problem) { return problem; }

PLACE_WAYLAND_PAGE

APPLY_PLACEMENT

std::string Place(Browser* browser, HostedBrowser& hosted, uint64_t window_handle,
                  std::optional<PagePlacement> placement, uint64_t seq, bool shown_now) {
PLACE_NATIVE_PAGE

struct World {
  Page page;
  HostedBrowser hosted;
  uint64_t under = 0;
  uint64_t seq = 0;
};

void Check(bool holds, const char* rule, const std::string& path) {
  if (!holds) {
    std::cout << rule << " after " << path << "\n";
    std::exit(1);
  }
}

constexpr int kDepth = 7;
int explored = 0;

void Explore(const World& start, const std::string& path) {
  ++explored;
  if (path.size() == kDepth) {
    return;
  }
  Browser browser;
  const PagePlacement places[] = {{}, {190, 50, 501, 861, 0, 0, 501, 861}, {40, 20, 361, 411, 10, 0, 351, 411}};
  for (uint64_t window : {1, 2}) {
    World next = start;
    page = next.page;
    const Page before = page;
    const bool attached = WaylandPageAttachedTo(&browser, window);
    const PagePlacement& place = places[window];
    const std::string answer = Place(&browser, next.hosted, window, place, ++next.seq, true);
    const std::string step = path + (window == 1 ? "A" : "B");
    next.under = window;
    if (page.visible) {
      Check(page.size == gfx::Size{place.width, place.height} && page.clip.w == place.clip_width,
            "a page the window shows has that window's size", step);
      Check(page.expected == next.seq, "the app hears when the page drew that size", step);
    } else {
      Check(page.sizes_sent == before.sizes_sent || attached, "a page nobody sees waits for its first show", step);
    }
    Check(page.host == before.host, "placing a page never moves its popups and keys to another window", step);
    Check(page.offset_x == (attached ? place.x : before.offset_x), "popups keep the place they had in their own window", step);
    Check(answer.empty() == attached, "the app hears whether the page is attached", step);
    next.page = page;
    Explore(next, step);
  }
  if (start.under != 0) {
    World next = start;
    page = next.page;
    page.host = &surfaces[next.under];
    page.visible = true;
    ApplyPlacement(&browser, next.hosted, next.under);
    const PagePlacement& place = places[next.under];
    Check(page.size == gfx::Size{place.width, place.height} && page.offset_x == place.x,
          "a page that is shown has the place it was sent", path + "s");
    next.page = page;
    Explore(next, path + "s");
  }
  World hidden = start;
  hidden.page.host = nullptr;
  hidden.page.visible = false;
  Explore(hidden, path + "h");
}

int main() {
  Explore({}, "");
  std::cout << "ok " << explored << "\n";
}
