#include "ardia/desktop/ac_desktop_host_core.h"

#include <utility>

#include "ardia/desktop/ac_desktop_extension_windows.h"
#include "ardia/desktop/ac_desktop_tab_observer.h"
#include "chrome/browser/picture_in_picture/picture_in_picture_window_manager.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "content/public/browser/render_widget_host.h"
#include "content/public/browser/render_widget_host_view.h"

extern bool (*g_ardia_linux_present_companion)(BrowserWindowInterface*, bool);
extern bool (*g_ardia_linux_target_url)(content::WebContents*, const GURL&);
extern bool (*g_ardia_linux_renderer_unresponsive)(
    content::WebContents*,
    content::RenderWidgetHost*,
    const base::RepeatingClosure&);
extern bool (*g_ardia_linux_renderer_responsive)(content::WebContents*,
                                                 content::RenderWidgetHost*);

namespace ardia::desktop {
namespace {

DesktopExtensionWindowsDelegate* g_host = nullptr;

DesktopTabObserver* BoundTab(content::WebContents* contents) {
  auto* tab =
      contents ? DesktopTabObserver::FromWebContents(contents) : nullptr;
  return tab && !tab->key().empty() ? tab : nullptr;
}

bool PresentHostedPage(BrowserWindowInterface* browser, bool activate) {
  if (!activate || !browser || !g_host || !g_host->HostsBrowser(browser)) {
    return false;
  }
  if (!g_host->ParentOfBrowser(browser)) {
    return true;
  }
  auto* active = browser->GetTabStripModel()->GetActiveWebContents();
  if (auto* tab = BoundTab(active)) {
    const bool pip =
        PictureInPictureWindowManager::GetInstance()->GetWebContents() ==
        active;
    base::DictValue event;
    event.Set("event", "activation");
    event.Set("key", tab->key());
    event.Set("reason", pip ? "pictureInPicture" : "page");
    g_host->EmitToApp("bridge", std::move(event));
  }
  return true;
}

}

void InstallDesktopHostHooks(DesktopExtensionWindowsDelegate& host) {
  g_host = &host;
  g_ardia_linux_present_companion = &PresentHostedPage;
  g_ardia_linux_target_url = [](content::WebContents* contents,
                                const GURL& url) {
    auto* tab = BoundTab(contents);
    if (!tab) {
      return false;
    }
    tab->TargetURLChanged(url);
    return true;
  };
  g_ardia_linux_renderer_unresponsive =
      [](content::WebContents* contents, content::RenderWidgetHost* widget,
         const base::RepeatingClosure& restart) {
        auto* tab = BoundTab(contents);
        if (!tab || !widget ||
            (widget->GetView() && widget->GetView()->IsHTMLFormPopup())) {
          return false;
        }
        tab->RendererUnresponsive(widget, restart);
        return true;
      };
  g_ardia_linux_renderer_responsive = [](content::WebContents* contents,
                                         content::RenderWidgetHost* widget) {
    auto* tab = BoundTab(contents);
    return tab && widget && tab->RendererResponsive(widget);
  };
}

void UninstallDesktopHostHooks() {
  g_ardia_linux_present_companion = nullptr;
  g_ardia_linux_target_url = nullptr;
  g_ardia_linux_renderer_unresponsive = nullptr;
  g_ardia_linux_renderer_responsive = nullptr;
  g_host = nullptr;
}

}
