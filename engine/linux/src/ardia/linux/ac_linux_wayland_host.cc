#include "ardia/linux/ac_linux_wayland_host.h"

#include <algorithm>
#include <cmath>
#include <map>
#include <string_view>
#include <utility>

#include "base/no_destructor.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "content/public/browser/render_widget_host_view.h"
#include "content/public/browser/web_contents.h"
#include "ui/aura/window.h"
#include "ui/aura/window_tree_host.h"
#include "ui/base/base_window.h"
#include "ui/base/ozone_buildflags.h"
#include "ui/compositor/layer.h"
#include "ui/display/display.h"
#include "ui/gfx/geometry/rect.h"
#include "ui/gfx/geometry/rect_conversions.h"
#include "ui/gfx/geometry/rounded_corners_f.h"
#include "ui/gfx/native_ui_types.h"
#include "ui/linux/linux_ui.h"
#include "ui/ozone/platform_selection.h"
#include "ui/ozone/public/ozone_platform.h"

#if BUILDFLAG(SUPPORTS_OZONE_WAYLAND)
namespace content {
void ArdiaLinuxFallBackToSoftwareCompositing();
}

extern void (*g_ardia_wayland_sync_failed)();
extern void (*g_ardia_wayland_after_dispatch)();
extern void (*g_ardia_wayland_hosted_page_focused)(void* page_surface);
extern void (*g_ardia_wayland_hosted_page_gone)(void* page_surface);
extern void (*g_ardia_wayland_hosted_page_committed)(void* page_surface,
                                                     uint64_t seq);
extern uint64_t (*g_ardia_wayland_pointer_target)(uint64_t, float*, float*);
extern void (*g_ardia_wayland_hosted_pointer_lock)(void* page_surface,
                                                   bool locked);
extern bool (*g_ardia_wayland_hosted_key_claimed)(uint32_t time, uint32_t key);

namespace ui {
void* ArdiaWaylandDisplay();
void ArdiaWaylandTabDrag(void* host,
                         uint64_t origin,
                         uint32_t serial,
                         base::OnceCallback<void(uint64_t, float, float)> done);
void* ArdiaWaylandHostedSurface(gfx::AcceleratedWidget widget);
void* ArdiaWaylandHostedHostSurface(gfx::AcceleratedWidget widget);
bool ArdiaWaylandHostedAttach(gfx::AcceleratedWidget widget,
                              void* host_surface,
                              void* host_xdg_surface,
                              void* host_toplevel,
                              int offset_x,
                              int offset_y);
void ArdiaWaylandHostedDetach(gfx::AcceleratedWidget widget);
void ArdiaWaylandHostedDismissPopups(gfx::AcceleratedWidget widget);
void ArdiaWaylandHostedExpectCommit(gfx::AcceleratedWidget widget,
                                    uint64_t seq);
void ArdiaWaylandHostedInheritViewport(gfx::AcceleratedWidget widget,
                                       gfx::AcceleratedWidget shown);
void ArdiaWaylandHostedSetGeometry(gfx::AcceleratedWidget widget,
                                   const gfx::Size& logical_size,
                                   const gfx::Rect& logical_clip,
                                   bool shown_now);
void ArdiaWaylandHostedSetKeyboard(gfx::AcceleratedWidget widget, bool wanted);
void ArdiaWaylandHostGone(void* host_surface);
void ArdiaWaylandSetDialogParent(gfx::AcceleratedWidget dialog,
                                 void* parent_toplevel);
bool ArdiaWaylandHostedHasKeyboard(gfx::AcceleratedWidget widget);
float ArdiaWaylandHostedUiScale(gfx::AcceleratedWidget widget);
bool ArdiaWaylandHostedHasKeyboardFocus(gfx::AcceleratedWidget widget);
}
#endif

namespace ardiacore::linux_app {

namespace {

std::map<uint64_t, WaylandHostWindow>& Hosts() {
  static base::NoDestructor<std::map<uint64_t, WaylandHostWindow>> hosts;
  return *hosts;
}

ClaimedKeys& Claims() {
  static base::NoDestructor<ClaimedKeys> claims;
  return *claims;
}

aura::WindowTreeHost* TreeHostOf(BrowserWindowInterface* browser) {
  if (!browser) {
    return nullptr;
  }
  ui::BaseWindow* window = browser->GetWindow();
  gfx::NativeWindow native = window ? window->GetNativeWindow() : nullptr;
  return native ? native->GetHost() : nullptr;
}

#if BUILDFLAG(SUPPORTS_OZONE_WAYLAND)
gfx::AcceleratedWidget WidgetOf(BrowserWindowInterface* browser) {
  aura::WindowTreeHost* host = TreeHostOf(browser);
  return host ? host->GetAcceleratedWidget() : gfx::kNullAcceleratedWidget;
}

gfx::AcceleratedWidget WidgetOfNative(gfx::NativeWindow native) {
  aura::WindowTreeHost* host = native ? native->GetHost() : nullptr;
  return host ? host->GetAcceleratedWidget() : gfx::kNullAcceleratedWidget;
}

void ResizeWithPageContent(BrowserWindowInterface* browser) {
  content::WebContents* contents =
      browser->GetTabStripModel()->GetActiveWebContents();
  if (auto* view = contents ? contents->GetRenderWidgetHostView() : nullptr) {
    view->SetShouldUseDefaultDeadlineOnResize(true);
  }
}

bool KeyClaimedByApp(uint32_t time, uint32_t key) {
  return Claims().Take(time, key);
}
#endif

int ToDip(int value, double scale) {
  return static_cast<int>(std::lround(value / (scale > 0.0 ? scale : 1.0)));
}

bool ShowInactiveIfHidden(BrowserWindowInterface* browser) {
  ui::BaseWindow* window = browser ? browser->GetWindow() : nullptr;
  if (!window) {
    return false;
  }
  if (!window->IsVisible()) {
    window->ShowInactive();
  }
  return window->IsVisible();
}

}

bool IsRunningOnWayland() {
  const char* platform = ui::GetOzonePlatformName();
  return platform && std::string_view(platform) == "wayland";
}

void* EngineWaylandDisplay() {
#if BUILDFLAG(SUPPORTS_OZONE_WAYLAND)
  return IsRunningOnWayland() ? ui::ArdiaWaylandDisplay() : nullptr;
#else
  return nullptr;
#endif
}

gfx::Size WaylandSizeInDip(const gfx::Size& logical_size) {
  if (!ui::OzonePlatform::GetInstance()
           ->GetPlatformRuntimeProperties()
           .supports_per_window_scaling) {
    return logical_size;
  }
  const auto* linux_ui = ui::LinuxUi::instance();
  const float text_scale =
      display::Display::HasForceDeviceScaleFactor()
          ? display::Display::GetForcedDeviceScaleFactor()
          : (linux_ui ? linux_ui->display_config().font_scale : 1.0f);
  return gfx::ScaleToEnclosingRectIgnoringError(
             gfx::Rect(logical_size), 1.0f / std::clamp(text_scale, 0.5f, 3.0f))
      .size();
}

std::optional<WaylandHostWindow> WaylandHostFromSurface(
    const ArdiaEngineWindowSurface* surface) {
  if (!surface || surface->kind != ARDIA_ENGINE_SURFACE_WAYLAND ||
      surface->size < sizeof(ArdiaEngineWindowSurface) ||
      !surface->nativeSurface || !surface->nativeShellSurface ||
      surface->windowHandle !=
          static_cast<uint64_t>(reinterpret_cast<uintptr_t>(surface->nativeSurface))) {
    return std::nullopt;
  }
  return WaylandHostWindow{surface->nativeSurface, surface->nativeShellSurface,
                           surface->nativeToplevel};
}

void RememberWaylandHost(uint64_t handle, const WaylandHostWindow& host) {
  Hosts()[handle] = host;
}

void WaylandTabDrag(uint64_t handle,
                    uint64_t origin,
                    uint32_t serial,
                    base::OnceCallback<void(uint64_t, float, float)> done) {
#if BUILDFLAG(SUPPORTS_OZONE_WAYLAND)
  if (auto host = WaylandHostOf(handle)) {
    ui::ArdiaWaylandTabDrag(host->surface, origin, serial, std::move(done));
  }
#endif
}

void ForgetWaylandHost(uint64_t handle) {
  auto found = Hosts().find(handle);
  if (found == Hosts().end()) {
    return;
  }
  const WaylandHostWindow host = found->second;
  Hosts().erase(found);
#if BUILDFLAG(SUPPORTS_OZONE_WAYLAND)
  ui::ArdiaWaylandTabDrag(host.surface, 0, 0, {});
  ui::ArdiaWaylandHostGone(host.surface);
#endif
}

std::optional<WaylandHostWindow> WaylandHostOf(uint64_t handle) {
  auto found = Hosts().find(handle);
  if (found == Hosts().end()) {
    return std::nullopt;
  }
  return found->second;
}

void* WaylandPageSurfaceOf(BrowserWindowInterface* browser) {
#if BUILDFLAG(SUPPORTS_OZONE_WAYLAND)
  const gfx::AcceleratedWidget widget = WidgetOf(browser);
  return widget != gfx::kNullAcceleratedWidget
             ? ui::ArdiaWaylandHostedSurface(widget)
             : nullptr;
#else
  return nullptr;
#endif
}

void InheritWaylandViewport(BrowserWindowInterface* browser,
                            BrowserWindowInterface* shown,
                            uint64_t parent) {
#if BUILDFLAG(SUPPORTS_OZONE_WAYLAND)
  if (WaylandPageAttachedTo(shown, parent)) {
    ui::ArdiaWaylandHostedInheritViewport(WidgetOf(browser), WidgetOf(shown));
  }
#endif
}

bool ShowWaylandPageInParent(BrowserWindowInterface* browser,
                             uint64_t parent,
                             int x,
                             int y,
                             int width,
                             int height,
                             double scale,
                             bool size_from_frame) {
#if BUILDFLAG(SUPPORTS_OZONE_WAYLAND)
  const std::optional<WaylandHostWindow> host = WaylandHostOf(parent);
  const gfx::AcceleratedWidget widget = WidgetOf(browser);
  aura::WindowTreeHost* tree_host = TreeHostOf(browser);
  if (!host || widget == gfx::kNullAcceleratedWidget || !tree_host) {
    return false;
  }
  if (!ui::ArdiaWaylandHostedAttach(widget, host->surface, host->shell_surface,
                                    host->toplevel, ToDip(x, scale),
                                    ToDip(y, scale))) {
    return false;
  }
  if (size_from_frame) {
    tree_host->SetBoundsInPixels(
        gfx::Rect(0, 0, std::max(1, width), std::max(1, height)));
  }
  return ShowInactiveIfHidden(browser) &&
         ui::ArdiaWaylandHostedSurface(widget) != nullptr;
#else
  return false;
#endif
}

bool PlaceWaylandPage(BrowserWindowInterface* browser,
                      uint64_t parent,
                      const gfx::Rect& frame,
                      const gfx::Rect& clip_in_frame,
                      uint64_t seq,
                      bool shown_now) {
#if BUILDFLAG(SUPPORTS_OZONE_WAYLAND)
  const std::optional<WaylandHostWindow> host = WaylandHostOf(parent);
  const gfx::AcceleratedWidget widget = WidgetOf(browser);
  if (!host || widget == gfx::kNullAcceleratedWidget) {
    return false;
  }
  if (ui::ArdiaWaylandHostedHostSurface(widget) == host->surface &&
      !ui::ArdiaWaylandHostedAttach(widget, host->surface, host->shell_surface,
                                    host->toplevel, frame.x(), frame.y())) {
    return false;
  }
  ResizeWithPageContent(browser);
  ui::ArdiaWaylandHostedSetGeometry(widget, frame.size(), clip_in_frame,
                                    shown_now);
  if (seq != 0) {
    ui::ArdiaWaylandHostedExpectCommit(widget, seq);
  }
  return true;
#else
  return false;
#endif
}

float WaylandUiScale(gfx::NativeWindow native) {
#if BUILDFLAG(SUPPORTS_OZONE_WAYLAND)
  const gfx::AcceleratedWidget widget = WidgetOfNative(native);
  if (widget != gfx::kNullAcceleratedWidget) {
    return ui::ArdiaWaylandHostedUiScale(widget);
  }
#endif
  return 1.f;
}

void RoundWaylandPage(BrowserWindowInterface* browser,
                      const gfx::RoundedCornersF& corners,
                      const gfx::Size& frame,
                      const gfx::Rect& clip_in_frame) {
  gfx::NativeWindow window = browser && browser->GetWindow()
                                 ? browser->GetWindow()->GetNativeWindow()
                                 : gfx::NativeWindow();
  if (!window || !window->layer() ||
      (corners.IsEmpty() && window->layer()->rounded_corner_radii().IsEmpty())) {
    return;
  }
  const float to_dip = 1.f / WaylandUiScale(window);
  const bool whole = corners.IsEmpty() || clip_in_frame == gfx::Rect(frame);
  window->layer()->SetClipRect(
      whole ? gfx::Rect()
            : gfx::ScaleToEnclosingRectIgnoringError(clip_in_frame, to_dip));
  window->layer()->SetRoundedCornerRadius(
      gfx::ScaleRoundedCorners(corners, to_dip));
  window->layer()->SetIsFastRoundedCorner(true);
}

void SetWaylandDialogParent(gfx::NativeWindow dialog, void* parent_toplevel) {
#if BUILDFLAG(SUPPORTS_OZONE_WAYLAND)
  if (IsRunningOnWayland() && parent_toplevel) {
    ui::ArdiaWaylandSetDialogParent(WidgetOfNative(dialog), parent_toplevel);
  }
#endif
}

void* WaylandSurfaceOfNative(gfx::NativeWindow native) {
#if BUILDFLAG(SUPPORTS_OZONE_WAYLAND)
  const gfx::AcceleratedWidget widget = WidgetOfNative(native);
  return widget != gfx::kNullAcceleratedWidget
             ? ui::ArdiaWaylandHostedSurface(widget)
             : nullptr;
#else
  return nullptr;
#endif
}

bool PlaceWaylandNative(gfx::NativeWindow native,
                        uint64_t parent,
                        const gfx::Rect& frame,
                        const gfx::Rect& clip_in_frame,
                        uint64_t seq,
                        bool shown_now) {
#if BUILDFLAG(SUPPORTS_OZONE_WAYLAND)
  const std::optional<WaylandHostWindow> host = WaylandHostOf(parent);
  const gfx::AcceleratedWidget widget = WidgetOfNative(native);
  if (!host || widget == gfx::kNullAcceleratedWidget) {
    return false;
  }
  if (!ui::ArdiaWaylandHostedAttach(widget, host->surface, host->shell_surface,
                                    host->toplevel, frame.x(), frame.y())) {
    return false;
  }
  ui::ArdiaWaylandHostedSetGeometry(widget, frame.size(), clip_in_frame,
                                    shown_now);
  if (seq != 0) {
    ui::ArdiaWaylandHostedExpectCommit(widget, seq);
  }
  return true;
#else
  return false;
#endif
}

void SetWaylandNativeKeyboard(gfx::NativeWindow native, bool wanted) {
#if BUILDFLAG(SUPPORTS_OZONE_WAYLAND)
  const gfx::AcceleratedWidget widget = WidgetOfNative(native);
  if (widget != gfx::kNullAcceleratedWidget) {
    ui::ArdiaWaylandHostedSetKeyboard(widget, wanted);
  }
#endif
}

void DetachWaylandNative(gfx::NativeWindow native) {
#if BUILDFLAG(SUPPORTS_OZONE_WAYLAND)
  const gfx::AcceleratedWidget widget = WidgetOfNative(native);
  if (widget != gfx::kNullAcceleratedWidget) {
    ui::ArdiaWaylandHostedSetKeyboard(widget, false);
    ui::ArdiaWaylandHostedDetach(widget);
  }
#endif
}

bool WaylandPageAttachedTo(BrowserWindowInterface* browser, uint64_t parent) {
#if BUILDFLAG(SUPPORTS_OZONE_WAYLAND)
  const std::optional<WaylandHostWindow> host = WaylandHostOf(parent);
  const gfx::AcceleratedWidget widget = WidgetOf(browser);
  return host && widget != gfx::kNullAcceleratedWidget &&
         ui::ArdiaWaylandHostedHostSurface(widget) == host->surface;
#else
  return false;
#endif
}

void HideWaylandPage(BrowserWindowInterface* browser, bool detach) {
#if BUILDFLAG(SUPPORTS_OZONE_WAYLAND)
  const gfx::AcceleratedWidget widget = WidgetOf(browser);
  if (widget == gfx::kNullAcceleratedWidget) {
    return;
  }
  SetWaylandPageKeyboard(browser, false);
  if (!detach) {
    ui::ArdiaWaylandHostedDismissPopups(widget);
    return;
  }
  ui::ArdiaWaylandHostedDetach(widget);
  if (ui::BaseWindow* window = browser->GetWindow();
      window && window->IsVisible()) {
    window->Hide();
  }
#endif
}

void SetWaylandPageKeyboard(BrowserWindowInterface* browser, bool wanted) {
#if BUILDFLAG(SUPPORTS_OZONE_WAYLAND)
  const gfx::AcceleratedWidget widget = WidgetOf(browser);
  if (widget != gfx::kNullAcceleratedWidget) {
    ui::ArdiaWaylandHostedSetKeyboard(widget, wanted);
  }
#endif
}

bool WaylandPageHasKeyboardFocus(BrowserWindowInterface* browser) {
#if BUILDFLAG(SUPPORTS_OZONE_WAYLAND)
  const gfx::AcceleratedWidget widget = WidgetOf(browser);
  return widget != gfx::kNullAcceleratedWidget &&
         ui::ArdiaWaylandHostedHasKeyboardFocus(widget);
#else
  return false;
#endif
}

void ClaimWaylandKey(uint32_t time, uint32_t key) {
  Claims().Claim(time, key);
}

void InstallWaylandHooks(const WaylandHooks& hooks) {
  Claims().Clear();
#if BUILDFLAG(SUPPORTS_OZONE_WAYLAND)
  g_ardia_wayland_sync_failed =
      hooks.after_dispatch ? &content::ArdiaLinuxFallBackToSoftwareCompositing
                           : nullptr;
  g_ardia_wayland_after_dispatch = hooks.after_dispatch;
  g_ardia_wayland_hosted_page_focused = hooks.page_focused;
  g_ardia_wayland_hosted_page_gone = hooks.page_gone;
  g_ardia_wayland_hosted_page_committed = hooks.page_committed;
  g_ardia_wayland_pointer_target = hooks.pointer_target;
  g_ardia_wayland_hosted_pointer_lock = hooks.pointer_lock;
  g_ardia_wayland_hosted_key_claimed =
      hooks.after_dispatch ? &KeyClaimedByApp : nullptr;
#endif
}

}
