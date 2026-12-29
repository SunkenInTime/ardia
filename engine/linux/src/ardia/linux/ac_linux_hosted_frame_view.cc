#include "ardia/linux/ac_linux_hosted_frame_view.h"

#include "third_party/skia/include/core/SkRRect.h"
#include "third_party/skia/include/core/SkRect.h"
#include "ui/base/hit_test.h"
#include "ui/base/metadata/metadata_impl_macros.h"
#include "ui/gfx/geometry/insets.h"

namespace ardiacore::linux_app {

LinuxHostedFrameView::LinuxHostedFrameView(BrowserWidget* widget,
                                           BrowserView* browser_view)
    : BrowserFrameView(widget, browser_view) {}

LinuxHostedFrameView::~LinuxHostedFrameView() = default;

int LinuxHostedFrameView::GetTopInset(bool restored) const {
  return 0;
}

void LinuxHostedFrameView::UpdateThrobber(bool running) {}

gfx::Rect LinuxHostedFrameView::GetBoundsForClientView() const {
  return bounds();
}

gfx::Rect LinuxHostedFrameView::GetWindowBoundsForClientBounds(
    const gfx::Rect& client_bounds) const {
  return client_bounds;
}

int LinuxHostedFrameView::NonClientHitTest(const gfx::Point& point) {
  return HTCLIENT;
}

gfx::Insets LinuxHostedFrameView::RestoredMirroredFrameBorderInsets() const {
  return gfx::Insets();
}

gfx::Insets LinuxHostedFrameView::GetInputInsets() const {
  return gfx::Insets();
}

SkRRect LinuxHostedFrameView::GetRestoredClipRegion() const {
  return SkRRect::MakeRect(SkRect::MakeWH(width(), height()));
}

std::unique_ptr<BrowserFrameView> CreateLinuxHostedFrameView(
    BrowserWidget* widget,
    BrowserView* browser_view) {
  return std::make_unique<LinuxHostedFrameView>(widget, browser_view);
}

BEGIN_METADATA(LinuxHostedFrameView)
END_METADATA

}
