#ifndef ARDIA_LINUX_AC_LINUX_HOSTED_FRAME_VIEW_H_
#define ARDIA_LINUX_AC_LINUX_HOSTED_FRAME_VIEW_H_

#include <memory>

#include "chrome/browser/ui/views/frame/browser_frame_view.h"
#include "ui/base/metadata/metadata_header_macros.h"

namespace ardiacore::linux_app {

class LinuxHostedFrameView : public BrowserFrameView {
  METADATA_HEADER(LinuxHostedFrameView, BrowserFrameView)

 public:
  LinuxHostedFrameView(BrowserWidget* widget, BrowserView* browser_view);
  LinuxHostedFrameView(const LinuxHostedFrameView&) = delete;
  LinuxHostedFrameView& operator=(const LinuxHostedFrameView&) = delete;
  ~LinuxHostedFrameView() override;

  int GetTopInset(bool restored) const override;
  void UpdateThrobber(bool running) override;
  gfx::Rect GetBoundsForClientView() const override;
  gfx::Rect GetWindowBoundsForClientBounds(
      const gfx::Rect& client_bounds) const override;
  int NonClientHitTest(const gfx::Point& point) override;
  gfx::Insets RestoredMirroredFrameBorderInsets() const override;
  gfx::Insets GetInputInsets() const override;
  SkRRect GetRestoredClipRegion() const override;
};

std::unique_ptr<BrowserFrameView> CreateLinuxHostedFrameView(
    BrowserWidget* widget,
    BrowserView* browser_view);

}

#endif
