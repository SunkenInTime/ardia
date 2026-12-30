#include "ardia/desktop/ac_desktop_host_core.h"

#include <utility>

#include "ardia/desktop/ac_desktop_extension_windows.h"
#include "ardia/desktop/ac_desktop_tab_observer.h"
#include "chrome/browser/picture_in_picture/picture_in_picture_window_manager.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "content/public/browser/render_widget_host.h"
#include "content/public/browser/render_widget_host_view.h"
#include "content/public/browser/web_contents.h"
#include "url/gurl.h"

extern bool (*g_ardia_linux_off_the_record_navigation)(content::WebContents*,
                                                      const GURL&);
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

bool OpenPrivateLink(content::WebContents* source, const GURL& url) {
  if (!source || !g_host || !url.is_valid() ||
      !(url.SchemeIsHTTPOrHTTPS() || url.SchemeIsFile()) ||
      url.spec().size() > 32 * 1024) {
    return false;
  }
  base::DictValue link;
  link.Set("url", url.spec());
  if (auto* tab = BoundTab(source)) {
    link.Set("disposition", "incognito");
    link.Set("userGesture", true);
    tab->Send("openWindow", std::move(link));
    return true;
  }
  auto* profile = Profile::FromBrowserContext(source->GetBrowserContext());
  if (!profile) {
    return false;
  }
  auto name = g_host->DesktopNameOf(profile->GetOriginalProfile());
  if (!name) {
    return false;
  }
  link.Set("event", "openPrivateLink");
  link.Set("profile", *name);
  g_host->EmitToApp("bridge", std::move(link));
  return true;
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
  g_ardia_linux_off_the_record_navigation = &OpenPrivateLink;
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
  g_ardia_linux_off_the_record_navigation = nullptr;
  g_ardia_linux_present_companion = nullptr;
  g_ardia_linux_target_url = nullptr;
  g_ardia_linux_renderer_unresponsive = nullptr;
  g_ardia_linux_renderer_responsive = nullptr;
  g_host = nullptr;
}

}
